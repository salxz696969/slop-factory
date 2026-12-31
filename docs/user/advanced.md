# Advanced

These are in **Settings → Advanced**.

## In the background

- **Keep the computer awake while agents work**: it does not fall asleep in the middle of their work. The screen may still turn off, and
  closing the lid still puts a laptop to sleep.
- **Get new commits for projects**: **Check** looks every ten minutes for what is new. **Check and pull** also brings it in, but only
  when nothing is changed and no agent works there.
- **Remove the worktrees of deleted chats**: their folders go too, unless something in them is not committed. The branch stays.
  Files that Git ignores, such as `.env`, go with the folder.

## Backup

**Back up** writes all chats and settings into one file. **Restore…** puts such a file in place of what is there now, and the app starts
again. What was there before is kept beside it in a folder called `before-restore-…`.

A backup has no passwords, sign-ins or MCP servers, and not the files of your projects. After restoring on another computer, sign in to
your agents again.

```sh
slop backup ~/Desktop/chats.slopbackup
slop restore ~/Desktop/chats.slopbackup
```

## Save one chat

**Save as a file** in the menu of a chat writes it as Markdown to your Downloads. `slop export <thread-id> [file]` does the same.

## Screen readers

Turn on **Screen reader support**, and VoiceOver, Narrator or Orca can read the window: the buttons, the fields and the text of the chat.
It is off at first, because it takes a little more work from the computer.

All of the app also works with the keyboard alone. See [Shortcuts](./shortcuts.md).
