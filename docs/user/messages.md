# Messages

Enter sends, and Shift+Enter begins a new line.

## What you can write

| Type        | To get                                                                                          |
| ----------- | ----------------------------------------------------------------------------------------------- |
| `@`         | A file or a folder of the project                                                               |
| `/`         | Commands: those of the app, of the agent, and of the project's `.claude/commands`               |
| `$`         | A skill                                                                                         |
| `!`         | A command for your shell; its output goes into the chat                                         |
| Up          | Your last message, when the box is empty                                                        |

The app's own commands are `/model`, `/login`, `/logout`, `/new`, `/fork`, `/side`, `/btw`, `/resume` and `/settings`. The rest
of the list comes from the agent, so it is not the same for all of them. Commands that only work in a terminal are left out.

## Files

Drag files into the chat, paste them, or use the paperclip (**Ctrl+U**). Pictures can have up to 10 MB each.

Pictures that an agent looks at show small below the line that says so. A click opens one large, and the arrow keys go to the next.
Messages that wait for their turn are faint until the pointer is over them.

## Write by voice

The microphone beside the send button, or **Ctrl+Shift+Y**, writes down what you say. A second click ends it, and you can still
change the words before you send them.

Your computer does this by itself, and the sound goes nowhere else.

- **Mac**: macOS asks once for the microphone and for speech recognition. It listens in the language of your Mac, if macOS can
  hear that language without the internet.
- **Windows**: it needs a speech language: **Settings → Time & language → Speech**.
- **Linux**: there is no microphone button.

## Model and effort

The button beside the send button opens the list of models, with the limits of each account. The slider at its end is the effort:
more takes longer and costs more. **Ctrl+Shift+M** opens the list too.

## What the agent may do

**Ctrl+Shift+A** chooses it for the open chat:

| Mode                  | What happens                                                  |
| --------------------- | ------------------------------------------------------------- |
| **Supervised**        | It asks before commands and changes to files                  |
| **Auto-accept edits** | It changes files by itself, and asks before anything else     |
| **Auto**              | The agent decides what is harmless, and asks about the rest   |
| **Full access**       | It never asks. It can do everything that you can do           |

**Alt+Y** allows a request and **Alt+D** refuses it. The questions of an agent have their answers below them; **Alt** with a number
chooses one.

## While it works

A message that you send meanwhile waits. Claude reads it at its next step, the others after their turn. Above such a
message:

- **Send now** lets Claude read it at once (**Ctrl+Shift+Enter**).
- **Alt+Up** changes it, and **Ctrl+Shift+Backspace** removes it.

**Ctrl+.** stops the agent.

## Change an earlier message

**Edit from here** below one of your messages goes back to that point. In a worktree, **Revert files too** also puts the files back.

## Long chats

The ring beside the name of the model says how full the memory of the agent is, in percent. Click it and go to **Context** to
change its size, and **Compact** has the agent sum up the chat to make room.

## Work in the background

When an agent leaves something running, such as a server, a watch on a log or a helper, a small line beside the paperclip says
so. Click it to see all of it, and for how long it runs.
