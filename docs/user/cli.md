# Command line

`slop` controls the running app from a terminal, and `slop --help` lists all of it. Agents that Slop Factory started already have it on their path. For your own terminal, add its folder to your path: on Windows and Linux `cli/<version>` beside the app, on a Mac `Slop Factory.app/Contents/MacOS`. Use `--state-dir <folder>` before the command if your desktop app uses a separate window state directory.

```powershell
slop app 'D:\UserData\Coding\snapkh'
slop state
slop commands
slop run layout.files
slop thread $threadId
slop split $threadId right
slop split $projectId right
slop panel $threadId
slop file 'D:\UserData\Coding\snapkh\README.md'
```

`state` returns project and thread IDs and the open project tabs. `commands` lists the actions in the desktop command menu and explains why an action is unavailable. `run` follows the same path as the command menu, including confirmation dialogs. `split` opens a thread at the `left`, `right`, `above` or `below` of the chat that has the keyboard, or `here` in its place. There is room for three in each direction. With the ID of a project it puts that project beside the one in front, and `here` shows it alone.

Use `slop run modelPicker.toggle` to choose a model and `slop run composer.effort` to open the same list with the keyboard on its effort slider. `slop run composer.compact` has the agent of the open chat summarize it. Use `slop run composer.increaseEffort` or `slop run composer.decreaseEffort` for one step. Verify the level with `slop screen effort.png`. The commands are disabled for models without adjustable effort.

## Agents

`slop agents` lists all agents, and which of them are on this computer and signed in. `slop agents install <id>` installs one with the command of its maker. Signing in needs a person: `slop run settings.open` opens the settings, where **Providers** has the button. `slop run welcome.open` shows the welcome window again.

## MCP

`slop mcp` lists the MCPs that every agent gets.

```sh
slop mcp add tests npx -y @playwright/mcp@latest
slop mcp add notes https://example.com/mcp
slop mcp check tests
slop mcp off tests
slop mcp on tests
slop mcp remove tests
```

`check` starts it and prints its tools. A change counts for agents that start afterwards; `slop run thread.restart` restarts the one of the open chat. See [MCP](./tools.md).

## Changes

`slop repos [folder]` lists the Git repos in a folder with their branch and how much is not committed. `slop edits <thread-id>` shows
what the agent of a chat edited, with or without Git.

## Backup and export

`slop backup <file>` writes all chats and settings into one new file, without passwords, sign-ins and MCPs. `slop restore <file>` puts it back at the next start of the app, and keeps what was there before in a folder beside it.

`slop export <thread-id> [file]` writes one chat as Markdown, or prints it without a file.

## App services

`slop methods` lists methods available to the signed-in app session. `slop rpc <method> [json]` calls a method with that session's permissions. Use `--first` to get the initial batch from a subscription. Use `-` as the JSON argument to read JSON from standard input.

```powershell
slop methods
slop rpc --first orchestration.subscribeShell
'{"threadId":"<thread-id>"}' | slop rpc --first orchestration.subscribeThread -
```

The method registrations and handlers in the Rust server define the JSON fields. Server responses are JSON and failed commands return a nonzero exit status. A timeout after a mutation can leave its outcome unknown. Use `state` or the method's read counterpart before retrying.

## Live talk

`slop voice live` lets the app say aloud what the agent of the open chat does while it works. With `slop voice matters` it only says which chat is finished, failed or needs you. `slop voice off` ends both, and `slop voice` shows what is chosen. `slop voice conversational` lets it think out loud like a coworker, `slop voice calm` keeps it to one short sentence. On a Mac with the voice engine a name such as `slop voice paul` chooses who speaks, also when a reply is read aloud, and `slop voice mac` takes the voice of the Mac. `slop voice system:<name>` takes one of the voices of the computer, on a Mac and on Windows. The last line that was said is `lastSpokenLine` in `slop state`.

## Chats from outside

`slop outside on` also lists the chats of agents that this app did not start: Claude Code, Codex and Copilot in a terminal or in another app. They are below your own agents, by folder or project, and move along while their agent works. `slop thread <id>` opens one. A message to it starts an agent here that goes on from a copy, so the other program keeps its chat as it was. Copilot chats, and chats whose folder is gone, can only be read. The chats of a project stand among its own agents. When a message here went on from a chat, the original leaves the list until somebody writes there again. `slop outside off` hides them.

## Folders that moved

On a Mac and Windows a project and its chats go along when you move or rename their folder. For one that moved before the app knew it, or to another disk, `slop moved <old folder> <new folder>` says where it is now. It also works when something is left at the old place. `slop moved <old folder> back` takes that back. No file is changed.

## Look and pets

`slop look` shows how the app looks now under `look`, and everything there is to choose under `options`. `slop look <part> <value>` changes one part in all windows at once. Use `on` or `off` for a switch, and `none` for no background, no typing sound or no hat. `layout` is `messages` (projects at the left) or `studio` (projects as tabs at the top, short rows in groups, and the limits below them). `stats` is what stands at the foot of the list, with commas between: `five` and `week` for the limits, `context`, `cost`, `tokens`, `agents`, `ram`, `cpu`, `gpu`, `network`, `disk`, or `none`.

```powershell
slop look theme angkor
slop look scene rain
slop look typing none
slop look layout studio
slop look stats five,week,ram,cpu
```

`slop look pets off` hides the pet, `slop look pet_place sidebar` or `chat` says where it walks, and `slop look pet fox` chooses another one. Verify it with the answer or with `slop screen look.png`.

`slop file <path>` opens a file, also a video or a document, and `slop run file.togglePreview` switches between its text and its preview. `slop run file.next`, `file.previous`, `file.left` and `file.right` go through the open files.

## Phone step details and alerts

Tap a work step to expand it. To read the same details from the CLI, get the thread's turn items with `orchestration.subscribeThread` above, then use the step's `id`.

```powershell
'{"threadId":"<thread-id>","itemId":"<step-id>"}' | slop rpc orchestration.getTurnItem -
slop rpc slop.phoneAlerts
```

A missing step returns `null`. The alerts command reports the number of active subscriptions in `devices`. The `enabled` field refers to the calling session.

On iPhone, use Safari's **Add to Home Screen**, launch the icon, and tap **Allow alerts for all projects** if prompted. Once permission is granted, every project, including each new project, sends alerts by default. The desktop app must be running. Tap an alert to open its thread.

Open **Projects** and tap a project's bell to mute it on this phone or turn it back on. Muted projects do not count toward the Home Screen badge. **Projects → Notifications** switches all alerts off or on and preserves individual mutes.

Only the phone can grant browser permission. After permission, `slop rpc slop.setPhoneAlerts -` accepts a JSON object with the browser's `subscription` from standard input. Inside `subscription`, pass `mutedProjectIds` as an array of project IDs to exclude. Omit it for all projects. Verify the list using `slop rpc slop.phoneAlerts` in the same session. Passing `{"subscription":null}` disables alerts for that session. Check the returned `enabled` value. Keep subscription data private.

## Desktop updates

Run `slop update status` to see the running version. Use `slop update` to check for and install a newer release. The desktop waits for active threads to finish before restarting. Restarting closes terminals and their commands. After the app reconnects, run `slop update status` again to verify the version and restart result. On a paired phone, open Projects and tap **Update desktop** for the same controls.

## Desktop controls

`slop windows` lists each open window. Commands default to window zero. Use `slop --window <id>` before a command to direct it to another window. The `window` command accepts `focus`, `minimize`, `maximize`, `restore`, and `close`.

`slop screen <png-path>` captures the app window. Divide pixel coordinates from the screenshot by the returned `pixelsPerPoint` to get coordinates for `slop input`.

```powershell
slop screen local-app.png
'{"kind":"click","x":112,"y":48}' | slop input -
'{"kind":"text","text":"Example"}' | slop input -
'{"kind":"key","chord":"Ctrl+A"}' | slop input -
```

Use `move` with `x` and `y` to hover. Use `button` with a position, a button name, and `down: true` or `down: false` to hold and release the mouse button. Use `scroll` with a position plus `dx` and `dy` in points. Input affects the Slop Factory window. Native Windows file pickers can be handled through a command that takes the path directly, such as `slop app` or `slop file`.

## Browser controls

Hold **Right Ctrl** to see the browser shortcuts. To check the current bindings from the CLI, run
`slop commands` and read the `shortcuts` array for each command. The first key appears in the overlay.

| Command | Default key | Effect |
| --- | --- | --- |
| `slop run preview.focusToggle` | F6 | Switch between the browser (including the address bar) and the chat input |
| `slop run chat.focus` | Alt+C | Return to the chat input |
| `slop run preview.toggle` | Ctrl+Shift+J | Open or focus the browser, or hide it when focused |

Run `slop commands` after each switch. The name of `preview.focusToggle` tells you where the next press will go.

Open a tab alongside a thread with `slop page <url> <thread-id>`. Use the returned `tabId` with `slop browser status`, `snapshot`, `screen`, `navigate`, and `act`. The browser preserves the user's control of any tab they are using. `snapshot` returns page text and locators. `screen` returns PNG data in base64.

```powershell
slop page 'http://localhost:3000' $threadId
slop browser snapshot $tabId
'{"action":"click","selector":"button[type=submit]"}' | slop browser act $tabId -
```
