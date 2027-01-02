# Notes of the Rust only version

These notes are for the next session that goes on from here.

## The toolkit: egui 0.38 with OpenGL

Chosen on 24 December 2026 after a small test program with 100,000 lines in six scripts:

- Khmer, Devanagari and Thai are joined and stacked correctly, Arabic is joined and in order inside a
  phrase, Chinese, Japanese, Korean and emoji show. egui shapes with HarfRust since version 0.38 and
  takes missing letters from the fonts of the system. **It has no full right-to-left layout.**
- Long lists draw only what is visible. Text can be selected across several labels. Input methods work
  through winit.
- 49 MB of private memory on Linux with a software renderer, one program of 8 MB (13 MB for Windows).
- It builds for Windows from here with mingw-w64.
- Everything is drawn at places we choose, so the measured positions of the web app can be used as they are.

Looked at and not taken: iced (no selection across texts), GPUI and Slint (heavier, GPUI needs the
Microsoft shader compiler, Slint has its own license), own drawing with winit and Parley (lightest, but
selection, input fields, menus and scrolling would all have to be written first).

## Where things are

| File               | What                                                                                      |
| ------------------ | ----------------------------------------------------------------------------------------- |
| `client.rs`        | The WebSocket protocol on a thread of its own, signing in, connecting again               |
| `model.rs`         | Projects, threads and the open conversation; which group a thread is in                   |
| `app.rs`           | State of the window, what is asked for and what happens with the answers                  |
| `bar.rs`           | Project tabs, heading, bottom strip, menu lines                                           |
| `sidebar.rs`       | The four groups                                                                           |
| `timeline.rs`      | The lines of a conversation: folding, tool calls, what opens; draws them                  |
| `writing.rs`       | How fast a reply is written out, and which part of a growing text can be shown            |
| `flow.rs`          | How the rows of a conversation move together                                              |
| `markdown.rs`      | Markdown laid out in blocks that are kept while a reply grows; selection                  |
| `highlight.rs`     | Colors for code, without grammars                                                         |
| `drafts.rs`        | All that was typed and has not arrived: sending, coming back, moving, restart             |
| `composer.rs`      | Message box, models, access, approvals, questions, queue, new thread page                 |
| `picker.rs`        | The list of models: Favorites in their rank (slot 1 starts new chats) and All models      |
| `context.rs`       | The ring of the context window and the menu for its size                                  |
| `tips.rs`          | The line with a tip above the message box; `rust/src/tips.rs` counts                      |
| `branches.rs`      | Folder and branch of a new thread, branches and commits to compare with                   |
| `links.rs`         | Links in replies to files of the project                                                  |
| `menu.rs`          | Lists after `@`, `$` and `/`, and commands run with `!`                                   |
| `attach.rs`        | Files and pictures of the message box, uploads, one picture over the window               |
| `pictures.rs`      | Pictures from the server                                                                  |
| `viewers.rs`       | Views beside the chat: files, code, Markdown, changes                                     |
| `diff.rs`          | Reads patches                                                                             |
| `review.rs`        | Changes side by side, comments on their lines                                             |
| `edit.rs`          | Changing a text file                                                                      |
| `pdf.rs`           | PDF files, drawn by `hayro` on a thread of their own                                      |
| `mouse.rs`         | The mouse for programs in a terminal                                                      |
| `panes.rs`         | Which terminals stand together, their list, buttons and keys                              |
| `terminal.rs`      | Terminals                                                                                 |
| `actions.rs`       | Thread menu, rename, questions, all keys                                                  |
| `palette.rs`       | The command menu (Ctrl+Shift+P) and the idea box                                          |
| `commands.rs`      | The table of all actions: names, groups, usual keys, and why one cannot be done now       |
| `keys.rs`          | One shortcut: read from typed words, written, shown                                       |
| `shortcut_page.rs` | The settings: "Shortcuts", with a text box for the keys of each action                    |
| `contents.rs`      | Searching in the files of the project, Ctrl+Shift+F                                       |
| `dialogs.rs`       | Add a project                                                                             |
| `pages.rs`         | The pages over the window; ideas                                                          |
| `accounts.rs`      | The settings: accounts                                                                    |
| `signin.rs`        | The settings: signing in to an account and out of it                                      |
| `new_account.rs`   | The settings: the window that adds an account                                             |
| `priority.rs`      | The settings: "Account priority", an order of the accounts that is only for the eye       |
| `warnings.rs`      | The triangle below the threads, and the note above a chat about its agent                 |
| `machine.rs`       | The settings: version, clients, pairing links; the choice of a color                      |
| `tool_servers.rs`  | The settings: MCP for all agents; `rust/src/mcp_servers.rs` keeps them                    |
| `advanced.rs`      | The settings: work in the background, backups, screen readers; saving one chat            |
| `reader.rs`        | What a screen reader hears: `.hint(...)` names a button, else its painted words do        |
| `dictation.rs`     | Writing by voice; `webview/src/ears.rs` hears on a Mac, `dictation.ps1` on Windows        |
| `welcome.rs`       | The welcome of the first start                                                            |
| `install.rs`       | Where the program lives on Windows and Linux; `setup.rs` is the window that asks          |
| `voices.rs`        | The voices of the computer                                                                |
| `activity.rs`      | The activity page                                                                         |
| `light.rs`         | The light over the words of what runs now                                                 |
| `spark.rs`         | The star, the words and the colors of work                                                |
| `lens.rs`          | A closer look with two fingers or Ctrl and the wheel, and moving around in it             |
| `limits.rs`        | Rings and the usage page                                                                  |
| `memory.rs`        | What uses the memory, behind "RAM"; the server's part is `extra/memory.rs`                |
| `meters.rs`        | RAM, CPU, GPU, network and disk in the bottom bar; `rust/src/meters.rs` asks the computer |
| `log.rs`           | What goes into the activity log                                                           |
| `notices.rs`       | Notifications; `webview/src/notices.rs` shows them                                        |
| `inside.rs`        | The server in the same program                                                            |
| `theme.rs`         | Fonts, icons, text styles, and the names of the colors                                    |
| `look.rs`          | The themes, light and dark, corners, and the colors that come of them |
| `look_page.rs`     | The settings: "Look"                                                                      |
| `key.rs`           | Buttons. The main one is the cap of a keyboard                                            |
| `rail.rs`          | The strip at the left edge: all agents, the projects, and what is for the whole window    |
| `sidebar.rs`       | The list of agents beside it                                                              |
| `heading.rs`       | The heading over the chat, with the buttons for what opens beside it                      |
| `scene.rs`         | The pictures behind the chat, and how much of them the theme covers                       |
| `pets.rs`          | A pet for each agent: which one, its name, its mood, and how it stands on the message box |
| `sounds.rs`        | The sound of typing, and those for an agent that is done or needs the person              |
| `menu_bar.rs`      | The menus of a Mac at the top of the screen; `webview/src/mac.rs` shows them              |
| `mascot.rs`        | Stack, who stands on empty, loading and failed pages                                     |
| `talk.rs`          | Live talk: what is worth saying while an agent works, and when; `speech.rs` says it       |
| `mac.rs`           | What only a Mac needs: the PATH of the person when Finder starts the app                  |
| `safe.rs`          | What keeps a text that cannot be drawn from ending the program                            |
| `status.rs`        | What a measuring program may ask                                                          |
| `text_size.rs`     | The text size of Windows                                                                  |
| `minimap.rs`       | The map of the turns at the left edge                                                     |
| `project_icons.rs` | Icons, emoji and letters of projects, and the window to choose them                       |
| `emoji.rs`         | Emoji from the font of the computer that has them in color                                |
| `file_icons.rs`    | Colored icons of files; `tools/file-icons.mjs` makes their table                          |
| `file_picker.rs`   | The box that opens a file by its name (Ctrl+P)                                            |
| `file_tree.rs`     | The tree of files, also beside an open file, and the line above that file                 |
| `find.rs`          | Finding words in the open thread, and the marks behind them                               |
| `folds.rs`         | What stays of a finished turn when its work is folded                                     |
| `shortcuts.rs`     | Which key does what, the person's own ones, what each command does, links to threads      |
| `strip.rs`         | Rows of tabs that scroll sideways when they do not fit                                    |
| `switcher.rs`      | Ctrl+Tab: which row of the thread list is lit while Ctrl is held                          |
| `reading.rs`       | When a reply counts as read                                                               |
| `replies.rs`       | Answering one reply, going back to an earlier message                                     |
| `rich.rs`          | Markdown in the message box, drawn as what it means; the text stays as typed              |
| `chips.rs`         | Files and threads in the message box as chips                                             |
| `search.rs`        | Search in the thread list, and messages in the command palette                            |
| `title_menu.rs`    | Menus of the title and of a project tab                                                   |
| `windows.rs`       | Several windows                                                                           |
| `beside.rs`        | Where a side chat stands: right of the main chat, or floating while a view is open        |
| `side.rs`          | Side chats, and the commands `/side`, `/btw`, `/fork`, `/model`                           |
| `recall.rs`        | Up and Down in the message box: earlier messages, and an unread steer                     |
| `hands.rs`         | The open and the closed hand of the mouse, for what can be dragged                        |
| `floating.rs`      | The floating chat: a side chat in a panel over the window, and its button at the edge     |
| `room.rs`          | What gives way in a small window; sizes of lists and dialogs there                        |
| `copied.rs`        | Selecting copies; the card at a link with its address                                     |
| `select.rs`        | Selecting any painted text of the window, as in a browser                                 |
| `to_box.rs`        | Alt+C: the keyboard goes to the message box of the main chat, from everywhere             |
| `stored.rs`        | What the window remembers: tabs, drafts, sign-in                                          |
| `keyboard.rs`      | Who has the keyboard: fields, menus, dialogs, and the message box below them              |
| `launcher.rs`      | The buttons at the top right, and what the empty panel beside the chat shows              |
| `browser.rs`       | Tabs of the browser: what they do, their keys, and where their pages belong               |
| `browser_view.rs`  | What is around a page: address field, menu, start page, finding words                     |
| `page_host.rs`     | What the server knows of the tabs, and what agents do with their pages                    |
| `covers.rs`        | Finds what is drawn over a page, for the holes in it                                      |
| `addresses.rs`     | What is typed in the address field: an address or words to search for                     |
| `update.rs`        | A newer release: finding, downloading and changing to it, and going back if it fails      |
| `upstream.rs`      | The page "T3 Code updates"; the server's part is `extra/upstream`                         |
| `webview/`         | The pages themselves, with WebView2: a crate of its own, because of `unsafe`              |
| `webview/src/webkit_agent.rs` | What agents do with a page on a Mac, as WebKit has no protocol for developers |

Fonts: Inter (from the package the web app uses) and the font of Lucide icons, both made into `.ttf`.

## In which group a thread is

- "Recently done" holds finished threads, including ones the person has read. The server says how a reply ended (`ending`, see `rust/NOTES.md`);
  until then the thread is at "Working" as "Checking". What stopped, failed, asks, is not finished or could not be
  checked is at "Needs my input" and stays there after it was read, until the person answers or moves it.
- Archive holds threads moved by hand or by the server after a week of inactivity. Reading a reply clears its unread indicator.
- Read means 10 seconds on the screen (`reading.rs`), with the window in front and without unsent words in the box. The
  seconds begin when the person opens the thread, or first moves something after the reply came: a reply that came
  while nobody was there stays unread.

## Requests, places and unsent text

These rules came out of `trial/REVIEW-rust-only.md`. Fifteen of its findings had the same two causes.

- **`ask` remembers where the person was** (`Place`: thread, project, folder), and `Topic::fits` says which answers
  count only there. A new kind of request about files, changes or turns belongs in that list. An answer that names its
  owner itself, such as `Topic::Saved` or `Topic::Sent`, always counts, and must be put where that owner is.
- **Every request ends in `conclude`**, also without a connection. So whatever is taken out of a box goes into the topic
  and comes back from there. A topic with text in it belongs in `Topic::holds_text`: a window or side chat that closes
  waits a moment for those (`settle`) and puts the rest back.
- **Unsent things travel as one piece** (`Unsent`, `take_draft`, `put_back`): text, files, the answered reply, comments,
  model and worktree. Use `Stored::put_text` to bring words back, never `insert`, which would write over newer ones.
- **Two states can hold the same thread**, because a side chat and a second window are an `App` too. A side chat gives its
  unsent things to its window each second and when it leaves the screen; a window gives them to the first one when it
  closes (`adopt`).
- **The box holds `box_key`, not always the draft:** the words for an open question are kept under `answer_key`. Fields that
  show different texts need different ids or `clear_undoer`, because egui keeps what can be undone by the id.
- **What is sent goes as it was when Enter was pressed.** If it has to wait, as for a change of the access, it waits whole
  (`Composer::hold`), and never as "send again later". An answer empties only the field it came from, and only when that
  still holds the same words (`save_idea`).
- **What is on its way is written down too** (`UnderWay`), so a crash loses nothing. A new topic with text in it belongs there.
- A file is named by its folder and path with a NUL in between (`place_of`), because both can hold any other letter.
- When the connection ends right after sending, nobody knows whether the message arrived. It comes back into the box, so
  it can be there twice, but never not at all.
- Changed files are known by folder and path (`App::edits`), and a save says which content it replaces.

`app::fake::window()` gives a window whose server is the test: `wire.asked(tag)` is what it asked for, `app.finish(id, …)`
answers it, early, late or never. Everything above has such a test.

## Nothing from outside ends the program

- What takes apart a text, a file or an answer runs in `safe::tried`: each block of Markdown, each row of a conversation, each
  piece of news, the reader of a terminal, and the whole picture of a window. `safe::tried` cannot catch a full stack, so
  whatever calls itself needs a limit, as `DEEPEST` in `markdown.rs`.
- `problems.txt` beside `window.json` names the place in the source of each failure, without any text.
- `opening` in the same folder names the threads that came to the screen in the last 2 seconds. When it is there at a start, the
  program ended there, and those threads stay closed.

## How the look was made

Positions, sizes and colors were read out of the running web app at 1440 x 900 with
`getBoundingClientRect` and `getComputedStyle`, not guessed from the class names. Do the same for each
new screen, then put both screenshots side by side.

## What floats, and what does not

Everything that floats over the window has one look: menus and their second menus, lists, the command palette, search,
dialogs, sheets, notices, hints, hover cards, the find bars, "Scroll to end" and the button of the floating chat. Its colors begin with `popup`
in `look.rs`: the panel with its line, fields, buttons and key labels, and cards on a sheet. `theme::frame` and `theme::float` draw the panel, `theme::focus` the line in the accent of 1.5 around a field that has the
keyboard, and `theme::row` a row that is under the mouse, chosen with the keyboard or chosen in a list, with `theme::row_icon` for its icon and
`theme::row_small` for its keys and small words. Menus and lists have a radius of 12, dialogs and sheets 16.

Red is for deleting and errors, amber for warnings. A project and a thread group have no color of their own there, so `project_icon` is gray in a popup;
only what shows or chooses a color shows it. `color_in_popup` is the scale of the limits there.

What stands in the window has `panel`, `control`, `active`, `hover` and `code`: the message box, code, commands, cards in a conversation, tabs, views. A
part that is drawn in both, such as `button` or `key_cap`, asks `theme::pops`, which looks at the layer of its painter. The floating chat is a chat and no
popup: its layer is `Order::Middle`, below them.

A new pair of text and ground belongs in the test `text_can_be_read_on_every_gray` (at least 4.5 to 1).

## Themes

- Every color is a function of `theme.rs` that asks `look::current()`. Do not write a color as a number elsewhere: it would be wrong in a light theme.
- A `Theme` in `look.rs` has a few colors for dark and for light, and `Palette::of` mixes all others from them. Tests go over all themes in both, so a new
  one that cannot be read fails there.
- `look::changes()` counts up when the look changes. What keeps laid out text or painted pictures compares it.
- The choice stands with the other settings of the window. `slop_factory_server::provide_look` hands it to the phone page, whose `look.js` wears it.
- `glass.rs` paints glass. `edge` is the line around a pane: bright at the upper left, dim at the sides, and lit once more at the lower
  right. `theme::outline` draws it for the quiet colors `border`, `edge` and `popup_line`. `key.rs` paints every button that way.
- Menus, dialogs and tooltips become glass in `motion::layers`, at the end of a picture: each ground in the color `theme::popup()` gets the
  blurred window behind it (`patched/egui_glow/src/blur.rs`) and only so much of its color as the words need. Over a web page it stays solid,
  since no picture of the window shows that page.
- A theme has its own letters. `theme::letter` loads them; `Type::title` is the text style for titles, which some themes write in capitals.
- `scene.rs` paints the picture behind the chat (`page`) and a blurred one behind the strips at the left (`panel`). Both are covered with the
  ground of the theme until every word on it reaches 4.5 to 1. What stands on the page paints no ground of its own, or the picture ends there.
- `assets/pets.txt` has the drawings of the pets, and `assets/scenes` the pictures. Both were drawn for this app.
- A look from before the inbox layout is read as the usual one (`MADE`).
- Stack is drawn in `mascot.rs`, out of parts that are colored by the theme. `rust/phone/mascot.js` is written from there: run the test
  `the_phone_has_the_same_drawings` once with `WRITE=1` after a change. All limbs belong to the body.

## The bars in the color of the project

`Shades` in `bar.rs` has every ground of the bars, and `App::shades` gives those of the project in front. Do not write such a number elsewhere.

- The strip with the projects is `strip`. The second bar (the tabs of the views, the head of a side chat in its
  column) is `band` with the line `band_line`. The window paints it once over its whole width before anything else, so
  **what stands in it paints no ground of its own**. The bottom bar has the ground of the theme in every project, because the owner wanted it as in version 2 again. Only the thread list paints its part again, because it can lie over the chat.
- `front` is the open tab, `on` a button that is on. Home and a new tab have the grays of the theme, and so has everything unless "Project color" is on under Look.
- A new color for words or icons there belongs in the test `words_and_icons_can_be_read_on_every_bar_and_each_bar_stands_apart`. What does not reach
  4.5 or 3 to 1 goes through `theme::readable`, which makes it lighter only there; icons of files do so with `file_icons::draw_on`.
- What is inside a view begins below the bar on the ground of the theme, with gray buttons.

## Motion

`motion.rs` holds every time and curve, taken from the web app, and `rows.rs` the rows of the thread list. A value (`toward`,
`shows`, `lit`) asks for pictures only until it is there. Menus, dialogs, hints and notices need nothing of their own:
`motion::layers` runs at the end of each picture, moves what is new and draws what is gone from its last shapes, so nothing in it
can be clicked. **A new `layer_painter` that should move belongs in `loose()` there.** What a person does must never wait for it.

In the conversation and around the message box:

- **A row has its last place at once** (`flow.rs`). It is drawn from where it stood in the picture before on its way there. So
  `App::measure`, scrolling and clicks know nothing of the motion, and no text is laid out for it. What a growing reply and a
  growing message box do is smooth by itself and is taken out of the way first, or the page would lag behind.
- **`motion::passing`** is for anything else that comes and goes. It keeps the last shapes and paints them while they fade. What
  is simply not drawn any more fades too; saying that it is not there chooses what lies over it, as the box over a strip.
- `App::settles` is true until a thread was drawn once: what it brings along is there at once.
- `motion::ahead` is a value that is one picture ahead, for room that a person waits for.
- **`motion::slide`** moves what was just painted, with its clips, and nothing else. The column of a side chat and the main chat beside it use it (`Slide` in
  `beside.rs`), so no text is laid out again on the way. Over a web page the floating chat uses it too, before `place_pages` looks for holes, so the hole goes along.
- **A reply is written out by the window alone** (`writing.rs`, `Document::cut`). It is laid out whole and then cut off, so no word
  jumps to another line. `Item::is_new` says that an entry came as news and not with the thread. While an agent still writes, `settled`
  holds back signs of Markdown whose other end is missing.

`trial/look/stage.mjs` opens the web app and this window on one server, takes pictures of both and films the window.

## Actions and their keys

- **A new action belongs in `ACTIONS` in `commands.rs`** and in `run_command` in `shortcuts.rs`. Then it is in the command menu, in "All shortcuts..." and in the settings by
  itself. `why_not` says why it cannot be done now. No other place may listen for a fixed key, or name one: `with_keys` puts the present keys behind words. Keys that nobody can
  change stand in `FIXED`.
- `Shortcuts::label` gives only keys that really run the command. `keys_of` and `OVER_PAGE` in `browser.rs` tell the pages which keys are ours; `OF_WEBVIEW` has those that
  WebView2 would use itself.
- An entry with the condition `false` takes all keys from its command. The web app knows that form too.
- While a box for keys has the keyboard (`writes_shortcut`), nothing may listen to keys. A new place that does must ask it.
- The server changes the file with `slopFactory.changeShortcuts`, see `rust/NOTES.md`.
- **Usual keys follow VS Code and Chrome** where the app has the same thing (`FEATURES.md`, "Keys like VS Code and Chrome"). A page keeps its own keys;
  only `OVER_PAGE` in `browser.rs` comes through, and F6 (`FOCUS_PAGE`) moves the keyboard into the page and back out.

## Zoom

`zoom.rs` has the size of all windows: the text size of Windows times one of Chrome's steps. egui's own keys for this are off, because they
forget the text size. Whoever keeps a `Galley` for longer than one picture has to lay it out again when `pixels_per_point` changes, or its
text gets blurred; the conversation and the file editor do.

`lens.rs` is the other zoom: two fingers, or Ctrl with the wheel. It is a plugin of egui between the window and the app, so nothing in the app knows
of it: the size of the window in points, all places and `hover_pos` stay as they are. What does not go through egui has to ask `lens::sight`, as the
web pages do. While it moves, the finished picture of the last size is stretched as a whole
(`transform_after_tessellation`), or lines and boxes would go to whole pixels each by itself and tremble; when it rests, `pixels_per_point` grows and texts are laid out again.
**Two fingers on the touchpad scroll as in Chrome** (`webview/src/touchpad.rs`): Windows moves an imagined page with Direct Manipulation, and
`zoom.rs` gives the same steps in whole pixels to `smooth_scroll_delta`. egui is not told of an event, because it would smooth them again.
A wheel goes 100 points for three lines, as in Chrome, with the smoothing of egui.
Whoever uses the wheel without a `ScrollArea` must set `smooth_scroll_delta` to zero, or the window moves too (`lens::take_rest`).

## Small windows

`room.rs` has the rules. A list or dialog takes its size from `room::width`, `room::list_height` or `room::dialog`, never a fixed one. Ask
`has_list`, `sees_list` and `views_cover_chat`, and not `sidebar_hidden` or `viewers.full`, which only say what the person chose. A key that
opens something in the chat belongs in the list at the begin of `run_command`, so that the chat is seen then.

egui says that a selection of text is done only when no other one was there before it. So `copied::begin` takes the old one away when the mouse is pressed.

Most words are only painted, so egui cannot select them. `select.rs` reads the texts of the finished picture instead: a drag that begins on such words marks all words between it and the mouse, in the panel where it began, and words under a later opaque fill (a dialog, a menu) are left out. A drag that begins on words egui selects itself (`theme::selectable`, the chat) stays egui's. It waits while egui drags something else.

## ClearType

egui has no ClearType, so `patched/epaint` and `patched/egui_glow` are changed copies of 0.38.1, taken in with `[patch.crates-io]`:

- `epaint/src/lcd.rs` is new. `text/font_face.rs` draws letters three times as wide there and `text/glyph_atlas.rs` leaves such
  texels as they are: coverage of red, green and blue with an alpha of 0, which nothing else in the atlas has.
- `egui_glow/src/painter.rs` asks for OpenGL 3.3 and blends with `ONE_MINUS_SRC1_COLOR`; `shader/fragment.glsl` says how much each
  color covers, with the contrast of Skia. When the driver refuses, `lcd::switch(false)` brings gray edges back.
- `cleartype.rs` asks Windows whether ClearType is on. It counts from the next start. On Linux `SLOP_FACTORY_CLEARTYPE=1` shows it.
- What is behind a dialog is blurred by `egui_glow/src/blur.rs`, another new file: `motion.rs` draws a mesh with the texture
  `blur::behind(key)`, and the painter takes the picture when it first meets it.
- Icons stay gray, because their fonts name `HintingTarget::Mono` (`theme.rs`).

**For a newer egui:** `diff -r` the copies with 0.38.1 from crates.io, take the new versions, and put those changes in again; the parts
`[lints]`, `[[bench]]` and `[[example]]` of their `Cargo.toml` go. Then `cargo test cleartype` must still be below 2.6, which
compares with a picture of Chrome on Windows (`specimen.rs`).

## Trying agents in the cloud: only through `tools/clean-room.sh`

Start every server for a test with `rust-ui/tools/clean-room.sh <work folder> <command>`. A changed
PATH is not enough, because the servers ask a login shell for it.

**This went wrong once:** on 24 December, 17:26 UTC, the TypeScript server was started with only a changed
PATH, and two test messages ("approve this") were answered by the real Claude with the access of the
sandbox. The other tries ended at the start of the program. The server was stopped and its test data
deleted. The tool above was written after that; it refuses to start when it finds a real agent.

## Done

- 24 December: the window with tabs, groups, heading and bottom strip, live from the TypeScript server.

- 24 December: conversation with live replies, folding, tool output, Markdown, code, tables, selection;
  message box with model, effort and access, sending, steering, queueing, stopping; approvals and
  questions; new threads. Tried with keyboard and mouse against the TypeScript server and the stand-ins.

- 24 December: without `--server` the Rust server of `../rust` runs inside. It is used as a library through
  `run_inside` and `import` in `rust/src/main.rs`; that file is both the program and the library.

- 24 December: thread menu, rename, archive, pin, mark unread, delete, new title; keys Ctrl+B, Ctrl+N,
  Ctrl+Alt+N, Ctrl+Shift+S, Ctrl+Tab, Alt+Shift+1 to 4, Ctrl+arrows, Escape, Ctrl+Alt+P.
- 24 December: the Windows program was started in Wine with its server inside: it signs in and takes typing.

- 24 December: terminals (Ctrl+J), files, code, Markdown pages, pictures and changes beside the chat, with
  Alt+0 to Alt+4 and Ctrl+Alt+arrows.

- 24 December: Ctrl+K, Alt+N, settings of the accounts, activity page and log, usage page with the limits,
  Ctrl+F, adding and removing projects; pictures and files with a message (button on Windows, drop, paste);
  PDF; lists after `@`, `$` and `/`; commands with `!`; fork from a reply; older messages load while
  scrolling up; views and window size come back at the next start.

## Known differences in what is done

- 25 December: "Move to project..." in the menu of a thread and in the command palette. `rust/src/core/moves.rs` changes only
  the record of the thread: no file is moved or deleted, and a worktree stays where it is. Codex goes on in its conversation.
  Claude keeps conversations by folder, so in the new one it reads what was said, as after a change of agent.

[WISHES.md](WISHES.md) goes through all that the owner asked for, one by one.

- No microphone. The web app shows one only with a server that can turn speech into text.
- Settings: no installing or updating of an agent, no "Connect a ChatGPT account instead", no order of models and none of the
  person's own, no "Auto-compact after" and "Compact idle threads" of Claude, no licenses. Only Codex and Claude can be added.
- "Account priority" works since `17ca37e8`: `rust/src/core/limited.rs` moves chats, and `for_new_thread` there chooses the account of a
  new one. The sentence below the list in the settings still says otherwise. The models of the list come from a plain list
  instead of the large one of the message box.
- The triangle for a full disk or a busy computer: on Windows the Rust server sees only the disk, as the TypeScript one does. The
  heaviest agents stand in it only with the TypeScript server, without "Move", and rows of threads have no triangle.
- "Dismiss notice" counts for its window and for those that are opened from it later, not for the others that are open.
- Costs and tokens (`spend.rs`) work with both servers since the Rust server counts them (`d0a93984`). A click on a model
  shows no details, and prices cannot be changed. Seen here only without any use, because the stand-ins write no history.
- Files with two kinds of line ends, or with a line over 300 KB, are only shown. So are files over 1 MB, as in the web app, up to
  64 MB; the web app shows the lines of a file up to 256 MB. A line shows its first 20,000 bytes there.
- Each letter typed in a file of 1 MB took 80 ms in the cloud, optimized and beside other builds, because the whole file is colored and laid
  out again. One of 300 KB takes about a third of that.
- The browser: see "The browser" below for what it lacks.

## T3 Code updates

The page lists what new releases of T3 Code brought. A click puts an item in the queue to be rewritten in Rust. Three files, all with
`format: 1`; a higher number is never read or written over. All of it is text from outside: shown as plain text, only addresses of
`github.com/pingdotgg/t3code` open, and none of it goes to an agent on the laptop.

- **`UPSTREAM-REVIEW.json` on `cloud/upstream-review`**, written by the weekly task that reviews stable releases, from 28 December 2026 on:
  `{format, checkedAt, reviewed, releases: [{version, date, url, verdict, items: [{id, title, what, why, advice: "worth"|"maybe"|"no",
  size: "small"|"medium"|"large", commits: [], files: []}]}]}`. An `id` must stay the same for ever and be there once. The app reads the
  file by HTTPS every six hours, after a failure every half hour, and when the page opens.
- **`UPSTREAM-QUEUE.json` on `cloud/upstream-queue`**, written only by the app: `{format, items: [{id, state: "queued"|"dismissed", at}]}` in
  the order of the clicks. The first click makes the branch, as an orphan. **Never make or push it by hand or in a test.**
- **`UPSTREAM-PROGRESS.json` on the same branch**, written only by the task to come: `{format, items: [{id, state:
  "working"|"ready"|"failed", at, branch, commit, note}]}`. An id in it can no longer be taken back.

**The task to come** takes the queued items one by one, oldest first. It writes `working` before it starts, then `ready` with the branch
and commit, or `failed` with a note in plain words. It never changes the queue file, pushes without force and fetches again when it is
refused. When a rewrite gets into the app, its id goes into `rust-ui/upstream-taken.json`, a plain list that is built into the program.

In the server (`rust/src/extra/upstream`): `choices.json` in the folder `upstream` of the data holds the queue as GitHub had it
(`sent`) and the clicks on top (`waiting`), which are written before anything is sent. `queue.git` is a bare clone of only that branch and can
be deleted at any time. A push that somebody else overtook is made again on top of theirs. Commits carry the name of the newest commit
on `main`. Only a client with `access:write` may ask, and only the first window chooses (`is_guest`).

The tests use a bare repo and a small web server. To try the window, map the address of the repo to a bare one with `insteadOf` in the
`.gitconfig` of the clean room, and put a made-up `review.json` in the folder `upstream`.

## Updates of this app

`update.rs` looks at the releases of this repo every five minutes. The arrow of the update is always at the foot of the thread list, and
blue once there is a newer `rust-v<number>`. One click looks, downloads and changes to it. It is also on the settings and in the list of commands.
Nothing is downloaded before the person asks for it.

- **Each push of code to `main` becomes a release** once the workflow "Build" passed. It counts on from the newest tag `rust-v<number>`; raise
  `RELEASE` in `build.rs` only for a larger step, such as to 5.0. GitHub names the SHA-256 of `slop-factory.exe`, and a file with another one is deleted.
- **To take a release back,** revert its commits on `main`: the app only goes to higher numbers, so the old code comes as the next release.
  To stop offering it meanwhile, delete the release but keep its tag, or its number would come again.
- **Threads that work are waited for**, unless the person chooses "Update now". Those that were stopped go on in the new version
  (`rust/src/core/recovery.rs`).
- **The program changes itself once its windows are gone:** it copies the threads to `before-update` beside the data, gives itself
  the name `slop-factory-before.exe`, puts the download in its place and starts it. The new program takes the file `updating`
  in the folder of the window away when it is connected. If that takes more than 90 seconds, or it ends with an error, the old
  one opens again. The threads are not put back by itself, because work may have gone on in them.
- **Trying it without a release:** set `SLOP_FACTORY_RELEASES` to the address of a list like that of GitHub. Without it only
  files of this repo are taken. Programs that nobody published, such as one built here, never look and show no arrow.
- **On a Mac** the program is the folder `Slop Factory.app`. A release has it as `slop-factory-mac.zip` for both processors with
  `VERSION-mac.txt` (the same file is there as `slop-factory-mac-arm64.zip`, for which older apps look), made by `mac/package.sh --pack` in the job "Program for a Mac". It is unpacked, its signature is checked, and
  the apps change places in the hidden folder `.slop-factory-update` beside the app. An app outside of a folder that can be
  written, such as one opened right where it was downloaded, says to move it to Applications. When that job fails, the
  release comes without these files, and the app for a Mac waits for the next one.
- **On Linux** a release has `slop-factory-linux-x86_64`, which the app takes, and `slop-factory-linux-x86_64.tar.gz` with the same program
  as `slop-factory-setup`, both with `VERSION-linux.txt`. `linux/package.sh` makes them and `linux/try.sh` installs, starts and removes them.
- **A program whose name has "setup" in it** asks to install itself (`setup.rs`). On Windows it goes to `%LOCALAPPDATA%\Programs\Slop Factory`, on
  Linux to `~/.local/share/slop-factory`. `install --quiet` and `uninstall --quiet` ask nothing.
- To try on real Windows: a minimized window, two windows, and a page of the browser that is open.

## Speed and memory

Measured on 25 December in the cloud, optimized, on Linux with a renderer that runs on the processor (so its memory and
work count here too). **Windows has other numbers**; `trial/measure.mjs` is for those.

A thread with 2,000 messages that are all loaded, drawn 1000 x 800 without the rest of the window:

|                              | Before | Now    |
| ---------------------------- | ------ | ------ |
| Until the first picture      | 433 ms | 7 ms   |
| Each picture after that      | 0.4 ms | 0.2 ms |
| Memory of the test program   | 194 MB | 29 MB  |
| Texts that are kept laid out | 2,000  | 52     |

The whole program with its server inside, 303 threads, one of them with 1,000 turns:

| What                                       | Private memory | Open files | Processor          |
| ------------------------------------------ | -------------- | ---------- | ------------------ |
| Started, at rest                           | 63 MB          | 34         | 1.2% of one core   |
| Long thread open                           | 108 MB         | 34         |                    |
| 300 other threads opened, then 200 again   | 165 MB, steady | 34         |                    |
| Four replies of 3,000 words at once        | 73 to 83 MB    | 58         | 7% of one core     |
| Six side chats, one after another          | 103 MB         | 82         |                    |
| 60 MB of terminal output while minimized   | 116 MB         | 85         | 0.3%, then nothing |
| Seven files and pictures opened and closed | 221 MB, steady | 40         |                    |
| Ten more windows                           | 198 MB         | 98         | 11%                |
| Those closed                               | 163 MB         | 38         |                    |
| Minimized                                  |                |            | 0%                 |
| Closing, until the program is gone         |                |            | about 50 ms        |

The rows are from several starts. What is really in use was followed with `heaptrack`: 55 MB during 300 thread changes,
60 MB after the files were closed, 58 MB after each round of six windows. So nothing leaks; the rest
of the private memory is what the allocator of Linux keeps for later. The open files besides are agents: each has a few until it was
idle for two minutes.

What keeps it that way:

- **Only rows within one screen of the visible part are laid out** (`App::measure`). The others have the height they had, or
  a guess from the length of their text. `Timeline::place` is the row that stays where it is when a guess was wrong, when older
  messages come, when the window gets another width, and when the person comes back to the thread. No other place may set the scroll
  position of a conversation.
- **A chunk is confirmed after it was used** (`Client::heard`), so the server waits for a slow window. egui does not draw a
  minimized window: `Windows::logic` listens for it.
- **Only the window with news is drawn** (`App::draws_in`, and `windows::waker` for work on other threads). A plain
  `ctx.request_repaint()` from another thread wakes only the first window. Web pages have one waker for all windows, so
  `Windows::logic` passes it on to those with pages.
- Pictures of messages are kept only near the screen once there are more than twelve, and only the file in front is laid out.
- The end of the program waits at most a second for the log, and a plain request ends after a minute without an answer.

## Trying the window here

Without `--server` the program starts agents itself, so start it only through `tools/clean-room.sh`.

`Xvfb` with `xdotool` and `import` works. Without a window manager the window gets no focus, so call
`xdotool search --name "Slop Factory" windowfocus` before typing.

Stand-ins: `STANDIN_EMAIL`, `STANDIN_PLAN` and `STANDIN_USED` in the environment of an account give each its own email and limits, and the message "spell /tmp/reply.md"
answers with that file in small pieces. Needs `libxkbcommon-x11-0`.

**Pictures in replies:** `reply_pictures` in `timeline.rs` loads them, and `paragraph` in `markdown.rs` gives them their place. Only replies set `Document::all_pictures`; in files a
picture among words stays a link. `windows_path` reads a path from the source, because the parser takes backslashes out.

**Links in replies** have a color and a sign for each place they lead to: `look_of` in `links.rs` chooses by what a click does, and the card at a link has the same color.
Blue is a page on the web, green one that this computer serves, amber a file (also as code, as in `src/main.rs:12`), pink a picture, violet mail, teal a thread, and gray opens nothing.
On the blue of a message they are lighter (`theme::on_message`). A hard space holds a sign to its words, for which `text/text_layout.rs` of the changed `epaint` has one more condition.

## The Windows program in Wine

Wine 9 works here only in a clean environment (`env -i`, which the clean room gives); with the variables of
the sandbox even `wine cmd` aborts. Wine lacks functions of `pdh.dll` that read the CPU, and real Windows
has them. For a test, compile a `pdh.dll` that exports all `Pdh…` names the program imports, each
returning `0xC0000BB8`, put it beside the program and set `WINEDLLOVERRIDES=pdh=n`.

**The processor time in Wine says nothing.** The program uses half a core there, also the first one of 24 December. It asks to
sleep for seconds (`MsgWaitForMultipleObjectsEx`), and Wine wakes it at once for a message that is not there.

- 25 December: everything is drawn as much larger as the text size of Windows says (`text_size.rs`,
  tried in Wine with the registry value 120), and messages of other days are dated as in the web app.
- 25 December: turn map; answer a reply; edit from an earlier message; search in the list and over all
  messages; menus of title and tab with the color of a project; several windows (Ctrl+Shift+N); side chats.
- 25 December: comments on changed lines, side by side view, saving files, variables and models in the settings; keys
  Ctrl+W, Ctrl+Shift+T, Ctrl+D, Ctrl+P, Ctrl+U, Ctrl+Shift+M, Ctrl+Alt+E, Ctrl+[ and Ctrl+]. Later:
  the person's own keys from `keybindings.json` count (`shortcuts.rs`). Keys in terminals and those with
  Enter stay as they are, and commands without a part in this window do nothing.
- 25 December: "Edit from here" goes on in the same conversation of Claude (`core/rewind.rs`), and a limit of Codex knows its
  reset (`limits::Heard::reset`, `limits::reset_in_words`). Both only with stand-ins; try them with the real ones.
- 25 December: **`--status-port <number>` is there** (`status.rs`), and is in the published program from
  `dbf78fb4` on.

## Signing in, and notes about agents

Compared with the web app side by side on 25 December, with the stand-ins and never with a real sign-in: ChatGPT in the browser, an
API key that is wrong and one that is right, the code of Claude, cancelling, signing out, an account that is added in three steps
or with "Sign in to Codex", one that is removed, and one whose Codex is too old.

- The server does it (`rust/src/core/signin.rs`) and the window only shows what `provider.auth.subscribe` tells. It is followed
  for one account at a time, while the settings are open (`follow_sign_in`).
- A key or code is only in its field and in the request. The field empties when the server took it, when another question
  comes, and when the settings close. Never put it into a topic, a notice or `Stored`;
  `a_key_is_kept_until_it_is_taken_and_never_written_down` watches that.
- Only http and https pages open, and only after a click.
- **An added account gets a folder of its own**, as in the web app since `d58d2fda`: `~/.claude-<id>`, or for Codex the
  `Shadow home path` `~/.codex-<id>`, which holds only the sign-in and links to the rest of `~/.codex`
  (`rust/src/core/shadow_home.rs`). One that was added before without such a folder still shares the sign-in of the first one:
  signing in there changes both.
- On Windows the page of Claude gives a code to paste, as the server cannot catch the page there. Tried here with a stand-in that
  prints the same address.

## No console windows

The program has no console, so Windows opens one for each command that is started without `CREATE_NO_WINDOW`, also for a
`.cmd` file. On the laptop a black window stayed in front as long as an agent ran. The flag was asked for, but `process-wrap`
8.2.2 emptied its list of wrappers before it asked them, so the job set its own flags and lost ours, and also did not end with the
program: agents went on after the program was ended by force. Version 10 repaired both.

- **Start a command only through `extra/process.rs`**: `command`, `without_console`, `together` (with a job), `run`, `run_whole`.
  `program::command` and `files::git` use them.
- `no_console_opens_for_an_agent` and `an_agent_ends_with_the_server` in `rust/src/core/program.rs` show both. They need Windows
  or Wine with a screen (`Xvfb`): build with `cargo test --target x86_64-pc-windows-gnu --lib --no-run` in `rust/`, then start the
  test program with `windows_tests` as its argument. The first one opens one console on purpose.
- Only the laptop can show it with Windows Terminal, which takes the place of the console there, and with the real agents.

## Notifications

`notices.rs` compares the thread list and usage limits with what they were, once for all windows, in `Windows::logic`,
which also runs while the window is minimized. Windows shows a notification when a thread is finished, asks something,
failed or reached a limit, or when an account's 5-hour or weekly usage limit resets or refreshes, while the app is not
in front (in-app, limit resets show a toast unless the Usage page is open, and paired phones receive a push alert that
opens Usage). Thread notices go away when the thread is opened, goes on or is archived; limit notices clear when Usage
opens, and a click opens Usage. Helpers, side chats, archived threads and replies that the person stopped say nothing.

- There is no switch in the settings: Windows has one for each app, under the name "Slop Factory" that `register` writes into the registry.
- A click is heard only while the program runs and keeps the notification (`SHOWN`), so they are all taken away when it ends.

## The status port

Off unless `--status-port` is given, and only on 127.0.0.1. `trial/measure.mjs` on `cloud/rust-compare` uses it.

| Question            | Answer                                                                                                                                                                              |
| ------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /list-visible` | `{"visible":true}` once rows of threads are on the screen                                                                                                                           |
| `POST /open-long`   | Opens the thread `bench-long`, also when the list comes later                                                                                                                       |
| `GET /long-visible` | `{"visible":true}` once messages of that thread are on the screen                                                                                                                   |
| `GET /keyboard`     | `{"keyboard":"app"}`, with web pages also `page`, `hidden page`, `page that did not say so` or `elsewhere`; `null` without pages. Ask twice, the first question draws a new picture |
| `GET /session?key=` | `{"cookie":"name=value"}` for the server inside, `null` before the sign-in                                                                                                          |

The session is given only with `--status-key <text>` on the command line and the same text after `key=`; another text
gets 403. Without a key on the command line the answer is always `{"cookie":null}`, and `measure.mjs` then goes on
without its own connection to the server. **To give it one, every run needs a new key,** because each
program on the computer could ask with a known one; the program refuses keys of less than 16 letters. So in `measure.mjs`
on `cloud/rust-compare` add `key: NodeCrypto.randomUUID()` to the variables of a run, and in `trial/measure-versions.json`
add `"--status-key", "{key}"` to `args` of `rust-only` and let `session` be
`http://127.0.0.1:{debug}/session?key={key}`. Programs before `cb959637` do not know `--status-key` and show their usage
instead of a window, so change it together with the program.

"On the screen" is said when the picture after the one with the rows begins, so it is never too early.
The list counts as visible with at least one row, and a first start shows "My laptop". The data of `measure.mjs`
has its threads there. Tried in Wine on 25 December with 307 threads, made ready as `measure.mjs` does it: list,
long thread and session answer. So the note `pending` of `rust-only` in `measure-versions.json` can go.

A question with another host name than `127.0.0.1:<number>` is refused, so that no web page can ask.

## Several windows and side chats

An `App` is the whole state of one window, with a connection of its own. `Windows` holds the first one and
the others, which are deferred viewports of egui. egui ends the program with the first window, so when that
one is closed it takes over the state of another. A side chat is an `App` too (`is_side`), which another one
draws in a part of itself through `chat_only`; it must not take global keys, files or the log.

**Where a side chat stands** is in `beside.rs`. `Viewers::beside` names the side chats of a thread, the newest at the end, and `Stored::beside` keeps them. Only
the last one shows: with nothing else open as a column right of the main chat (`split_for_column`, its width is `Stored::side_width`), and while a view is open
in the floating panel, left of the main chat (`first_spot`). `settle_sides` moves it at the begin of each picture. Its state in `sides` and the id of its message box stay
the same, so draft, scroll place and keyboard do too. `drawn_side` keeps it from being drawn twice in the picture in which it moves.

One side chat can float (`floating.rs`). `Stored::floating` names its thread, place and size, one for each window. `Floating::lent` says that it only floats for a view and
goes back by itself; without it the person made it float, and it stays. Its state stays in `sides` when the thread changes and while it is put aside, unlike the
others, which `put_sides_away` closes. As a tab among the views a side chat is still `View::Side`; when only such tabs are left they go to the column.
The button in the bar at the top calls `toggle_side`: a side chat of the column is lent to the floating chat and put aside, so it needs no hidden state of its own.

A message of the person has no ground in a side chat but a blue line (`message_ground`, `message_line` in `timeline.rs`). `App::ground` is what the conversation lies on.

## The night of 25 December

Two sessions worked side by side; all of `cloud/rust-full-more` is on `cloud/rust-full` since 23:30 UTC. New since
the program from `99ea09cb`:

- Costs and tokens on the usage page (`spend.rs`, the window's part), terminals side by side (`panes.rs`), the mouse
  in terminals (`mouse.rs`), windows that come back at the next start, "Thinking" and the moving light (`light.rs`).
- Icons of projects with their chooser (`project_icons.rs`), colored icons of files (`file_icons.rs`), emoji in color
  (`emoji.rs`), the logo on the window and the program (`build.rs`).
- Keys from one table with the person's own on top, "Copy link" and links to threads (`shortcuts.rs`); Ctrl+Enter on
  the page of a new thread starts it in the background, and in a thread sends and goes to the next one; Alt+Up edits
  the last waiting message, Ctrl+Shift+Enter sends the first one now.
- The branch below the box of a new thread, to see and to change; "main → Automatic", wrapped lines and white space
  in the changes; tabs that scroll when they do not fit.
- Repaired: Shift+Enter could send on a slow computer; a thread that waits for an answer could not be archived; words
  typed while nothing had the focus were lost; the color of a project was not saved by the TypeScript server; older
  messages were loaded each time a thread was opened.

Keys of the web app that do nothing here yet: Ctrl+S (put a draft aside), Ctrl+Z (undo in the thread list), F6
(next area), Ctrl+Shift+L (last worktree), Ctrl+O (open the editor).

## The browser

Each tab is a real page of WebView2 in a child window above the picture that egui draws, as in `tauri/` on
`cloud/tauri-app`, but without Tauri. **It is part of the program** on `cloud/rust-full` since 25 December. The cloud has no
WebView2, so real pages are only seen on the laptop.

Seen on the laptop with the program from `b1b26084`, at 120 percent, with real keys and clicks: a page opens after Alt+2 and
an address, sharp, with 60 pictures a second, and a click shows after 7 ms; the menu and the idea box lie over the page;
typing in the message box after a click there; Ctrl+Alt+B hides the panel and brings the same page back; the port of the
app is refused; after the last tab closes no process of WebView2 is left; the app closes in 0.2 s. Wrong was only the
field for finding words, see below.

- `webview/src/webview2.rs` is the only part that talks to WebView2. It follows `tauri/src/pages.rs`, which works on
  the laptop. New in it, and so the first places to look when something is wrong: the loader inside the program
  (`loader.rs`), the window found through OpenGL (`window_being_drawn`), the keyboard going back to the app after a
  click beside the page (`window_procedure`), pages that keep their opener, finding words, icons, the question before
  a download, and requests to the servers of the app being refused.
- `webview/src/stand_in.rs` takes its place on other systems and in all tests. With `SLOP_FACTORY_STAND_IN_PAGES=1`
  the window on Linux shows a gray sheet where the page would be, and red lines around its holes.
- Nothing of WebView2 is loaded before the first page. The last page that closes ends its processes; its library
  stays in the program until that ends.
- Every picture ends with `place_pages`: it looks at what egui painted above the page and gives the page a hole for
  each part. **A new `layer_painter` over the views must be named in `covers.rs`.** Behind a dialog, a picture of the
  page takes its place, so that it is dimmed like the rest.
- **A page can take the keyboard by itself.** On the laptop the field for finding words kept two letters, and the rest went to
  the message box, where Enter sent it. A stand-in page that reports the keyboard (`GotFocus`) when the second search takes
  the place of the first does exactly that: the app took every such report for a click into the page and dropped the focus of
  its field. (The id of the field was not the cause; it stayed the same.) Now a report without a click is
  `Event::FocusAlone`, and while somebody writes or searches the app takes the keyboard back. That WebView2 really reports
  it then is concluded and not seen, so the app also gives the keyboard back to a field that lost it in any other way.
- **Windows is asked who has the keyboard, not a note of ours.** On the laptop, after Ctrl+F, Enter and Escape in a page no key
  reached the app any more, and no click helped. The app gave the keyboard to its window only when it had noted that a page has
  it, and that note can be empty while Windows has the keyboard in the page: then Ctrl+Tab opened its list and closed it at once,
  because the window was not the one that writes, and a click did nothing. `webview/src/keyboard.rs` decides now, with
  `GetFocus`: each click beside a page, each key of the app in a page, a page that is hidden, covered or closed, and another
  thread or tab (`keyboard_follows_front`) call `SetFocus` when the window does not have it. `check_keyboard` compares with every picture.
  The field for finding words gives the keyboard back to where it was before.
  Tests with real windows (`webview2.rs`, in Wine with `Xvfb`) failed before and pass now, but a plain window takes the place of
  the page there. Why WebView2 did not report the keyboard is not known, and only the laptop shows whether Escape after
  a search is enough for its next key. `GET /keyboard` on the status port says where the keys go.
- Menus and dialogs: what lies over the message box belongs in `App::is_covered`, or Enter sends the message behind it. Each line
  of a menu goes through `keyboard::line`; a list below a search field uses `keyboard::list_keys`.
- Text fields: give each an id with `field_id` (`keyboard.rs`), and a line in the test
  `every_field_keeps_what_is_written_in_it`. A field that loses the keyboard without a click or key gets it back. When it is
  gone, its letters stay in the message box, but Enter sends them only after a pause of 1.5 seconds, and a notice says so.
- Data of the pages: `<state folder>/browser`. No page gets to the server of the app or to the status port. Only
  http and https open. Other programs open only after a click, and then WebView2 asks once more. A file is saved
  only after "Download". Camera, microphone, place and reading the clipboard are asked about in a bar above the page,
  as in Chrome, and a yes is kept for the site in the profile. Notifications stay refused, because a page could pass for
  the app.
- **As in Chrome** (28 December): passwords and addresses are offered and kept in each profile, never in incognito; F12 and
  Ctrl+Shift+I open the tools for developers in a window of their own; Ctrl+P prints; a video in full screen hides the
  chat and the thread list until it ends; in a page Ctrl+T opens a new browser tab (elsewhere it is still a new project
  tab) and Ctrl+PageDown, Ctrl+PageUp go through the browser tabs. Ctrl+Tab stays the list of threads. The menu with
  three dots has "Open in your own browser". Not seen with a real WebView2 yet.
- Hiding the views (Ctrl+Alt+B, Alt+Shift+2) keeps their tabs now, and the same key brings them back.

- **Agents** use the same pages, with the Rust server only: `preview_status`, `_open`, `_navigate`, `_snapshot`, `_act`,
  `_evaluate` and `_wait_for`. The server decides the steps (`rust/src/extra/agent_tools/browser.rs` and `page.js`) and asks
  the window that has the page (`page_host.rs`), which passes each step to WebView2 as a command of the protocol for
  developers. No port is open for it. An agent waits while the person has the keyboard in that page. It is offered these
  tools when a window is open as it starts and "Agent browser access" is on, which is the usual setting.
- With `--server` and the TypeScript server, agents have the browser of that server, and its pages do not show here.

Tried: tests with stand-in pages; the window on Linux with them, at 100 and 120 percent; an agent's key through a real
server and window to such a page; `page.js` in Chromium (`rust/bench/check-page-script.mjs`); and in Wine the program
finds its window, starts Microsoft's loader and says that WebView2 is missing. Not tried with a real WebView2 yet: agents,
and what "The browser on the laptop" names beyond the list above.

Different from today's app: no list of local servers on the start page, no sizes of phones, no recording, no picking of
elements. Agents cannot upload files, answer dialogs of a page, resize or record. While the window is minimized, pictures
of a page can fail. The tabs of a new thread that was never sent are gone when another thread is opened.

Memory on the laptop: 61 MB before the first page, about 242 MB with one page together with the processes
`msedgewebview2.exe`, which are the large part, as in the Tauri version.

### Agents, accounts and the screen (29 December)

- **A profile per account.** An agent's tabs get the profile `account-<id>`, named as its account, made the first time
  (`account_profile` in `browser.rs`, the server adds the account in `agent_tools/browser.rs`). Sign-ins of two accounts
  never mix, and the person can open that profile from "New tab in profile" to sign in once by hand.
- **Inside or outside the app.** Settings, card "Browser": `agentBrowserPlace` is `app` or `outside`, and
  `threadAgentBrowserPlace` holds the choice of single threads (the agent's name beside the address of a page it uses opens a menu that switches it).
  Outside, Claude starts with `--chrome` and gets no in-app browser tools; inside, with `--no-chrome`. Words about Chrome
  in an account's own launch arguments win. `Launch` in `core/claude.rs` holds the choice, so Claude starts again by
  itself at the next message. Codex follows when its session starts again.
- **The screen.** `screen_view`, `_click`, `_scroll`, `_type`, `_keys`, `_focus`, `_release` for every agent on Windows
  (`agent_tools/screen.rs`; the calls of Windows are in the crate `rust/screen`, because they need `unsafe`). One thread
  holds the screen at a time and lets go after 60 s without a step. Each thread asks first with a card of the window
  (`screen_card.rs`, question `screen-ask`); a physical Esc (a low-level hook ignores injected keys) or Stop in the bar
  takes the screen back, and the thread asks again. `agentScreenControl: "off"` turns it off. `slop desktop status|stop`.
  Not tried on a real Windows desktop yet.

### The browser on the laptop

1. Take `slop-factory.exe` from the run of the workflow "Build" on GitHub, compare its SHA-256 with `VERSION.txt`, and start it as
   in [README.md](README.md). It needs no other file. Note its memory at rest: about 68 MB, without `msedgewebview2.exe`.
2. Alt+Shift+2, then an address such as `example.com`. The page appears in the panel, sharp, with its title and icon in the tab.
   Note the memory of `slop-factory.exe` and of all `msedgewebview2.exe` that have `browser` of this state folder in their command line.
3. Click into the page, Ctrl+F, then write `Cars` slowly: the field has all four letters and the message box none. Enter
   goes to the next match, also several times. Escape closes the field, and the page has the keyboard. The same with the
   arrows of the field, and with a new word after them. This is what went wrong before.
   Then, without a click: Ctrl+Tab held lights a row of the thread list and letting go opens it; type a letter, which must be in the
   message box. Again with Ctrl+Shift+O instead, with a click on another thread, and with a click into the message box.
4. Menu with three dots, right click on the tab, Ctrl+Shift+P, Alt+N, settings, Ctrl+F: all on top of the page, at once.
5. Click into the page and type there; click into the message box and type there. Each time the words go to the right
   place. Then Alt+Tab away and back.
6. In the page: Ctrl+Alt+B twice, Alt+0, Alt+Shift+1, Alt+Shift+2, Ctrl+J, Ctrl+Alt+Left (held), Ctrl+L, Ctrl+F, Ctrl+R, Ctrl and +.
7. Move the edge of the chat, resize, maximize, minimize and restore the window, switch threads, and move the window to a screen
   with another scaling. The page stays in its place. Also with a second window (Ctrl+Alt+N), and after the first one is closed.
8. Links: one that opens a new tab, a sign-in with a pop-up window, `mailto:`, and a download (first "Not now", then "Download").
9. `http://127.0.0.1:14073/` (the port of the app) is refused, also as a link in a page.
10. Ask an agent in Slop Factory with the server inside: "Open localhost:5173 in the browser, click the first link and tell me
    what you see" (with any dev server). The page moves in the panel, and your keyboard stays where it is.
11. Close the last tab: no `msedgewebview2.exe` of it is left after some seconds.

## The review, 25 December

All 42 findings of `trial/REVIEW-rust-only.md` are done; what came out stands under each one there. Two sessions did
it, and `cloud/rust-full-rest` is merged. Tried in the window on Linux with the stand-ins: a waiting message changed with a
draft in the box and another project in between; files left with changes; a side chat with a draft; a pasted picture after the
program was ended by force; the program closed right after Enter; two windows with different drafts; Supervised and a message
at once; terminals of two threads; a link to a line of a file. The tests also ran as a Windows program in Wine.

The sign-in in `window.json` is sealed by Windows (`stored.rs`), so that file is of no use on another computer.

## The trial with real threads

`trial/prepare-trial.mjs` makes a copy in which nothing goes on by itself, and `trial/REAL-DATA.md` says what the server does at a
start, which keys are left out and how to go back. `trial/prepare-trial.check.mjs` shows it with stand-ins. **What the server newly does by
itself at a start must be added to all three.**

## Next

- The web app also looks for a file that a link names in other projects.
- On a real Windows: a second Codex account with a `Shadow home path`, because Wine makes no links (`shadow_home.rs`); the sealed
  sign-in after a restart, files copied in Explorer and pasted, a very long paste into
  PowerShell, a minimized window while an agent writes much.
- A comment that is being typed on a changed line is lost with the program.
- Costs and tokens on the usage page with the history of the real agents, next to the web app.
