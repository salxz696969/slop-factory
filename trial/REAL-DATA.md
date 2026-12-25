# The trial with your real threads

You try the Rust only version with a **copy** of your threads. Your normal Slop Factory and its data stay as they are. Your
**projects are not copied**: they are the real folders.

## Do this

You need Node 26. The names of the folders are examples.

1. Close Slop Factory if you can. The copy also works while it is open, but a closed one is the surest.
2. Make the copy. The new folder must not exist yet:

   ```powershell
   node trial/prepare-trial.mjs "$HOME\.t3\dev" "$HOME\slop-trial\userdata"
   ```

3. Read what it says it changed. It shows only counts, never text of messages.
4. Start the trial:

   ```powershell
   .\slop-factory.exe --data-dir "$HOME\slop-trial\userdata"
   ```

Do not use `slop-factory.exe import` for this. It copies too, but it changes nothing in the copy, so replies that were cut off go
on by themselves.

## What is safe

- The tool only reads your data folder. It refuses a new folder that exists, that is in or beside the old one (also through a
  link), or that is in a folder named `.t3`.
- Nothing starts by itself in the copy. Replies that were being written are ended, waiting messages are out of the queue,
  scheduled tasks and workflows are off, and nothing goes on after a limit. An open question stays, and only your answer sends it on.
- The trial has its own port, its own window settings and its own sign-in of the window. Both apps can be open together.
- Not copied: ideas, the activity log, other logs, and what terminals showed. Ideas that you write in the trial stay in the trial.

## What the trial can still change

- **Your project folders.** An agent that you send a message works in the real project or the real worktree, as always. So do
  the terminal, the file editor, commit, push, and removing a worktree.
- **The conversation of an old thread.** Codex and Claude keep their conversations in their own folders, and both apps
  use the same ones. A message in an old thread of the trial is then also part of what the agent remembers in your normal app.
- **The snapshots of an old thread.** They are in the Git folder of the project under the name of the thread. A new turn in the
  trial replaces the snapshot with the same number, and "Edit from here" deletes later ones and can put files back. After that,
  the changes of a turn and "Edit from here" can be wrong for this thread in your normal app.
- **Your sign-ins.** The trial uses the real sign-ins of Codex and Claude. **Signing out in the trial also signs out your normal app.**
- **Your usage.** Each message counts, as always.

**So write only in new threads or in forks.** A fork is a thread of its own, with its own conversation and snapshots. To be sure
about files too, add a second clone of a project to the trial and work in that one.

Threads of "My laptop" work in a new, empty folder beside the copy. An agent with full access can still reach the whole laptop.

## Keys and tokens

| Where                                        | What it can hold                                                                    | In the copy                                       |
| -------------------------------------------- | ----------------------------------------------------------------------------------- | ------------------------------------------------- |
| `secrets/` in the data folder                | Keys of accounts, keys you pasted, sign-ins for T3 Connect and Git, the signing key | Nothing of it. The server makes a new signing key |
| `settings.json`                              | Keys in variables, launch arguments and addresses                                   | Emptied                                           |
| `statev2.sqlite`, its sign-in tables         | Signed-in windows and phones, pairing codes, addresses of webhooks                  | Deleted                                           |
| `statev2.sqlite`, **your messages**          | A key that you or an agent wrote in a message                                       | **Still there.** Never share the copy             |
| `logs/`                                      | What terminals and agents printed                                                   | Not copied                                        |
| `~/.codex`, `~/.claude` and others like them | The sign-ins of Codex and Claude                                                    | Not copied. The trial uses them where they are    |

An account that signs in with Codex or Claude works at once. **Enter again** in the settings of the trial: the key of an account
that uses one. The tool names these accounts. An account whose own folder is inside the data folder gets a new, empty one, and
you sign in to it again.

## Going back

1. Close the trial window. Its agents end with it.
2. Open Slop Factory. It has everything as before, because the trial never wrote to its data.
3. Look at `git status` in projects where an agent of the trial worked.
4. Delete `slop-trial` when you no longer need it. New threads of the trial are only in there. If the trial made worktrees,
   they are in `slop-trial\worktrees`: keep what you need, then run `git worktree prune` in the project.

## What the server does by itself when it starts

Read from the source on 25 December. This is why the copy is changed.

| On a folder that was in use                                                                                                                                   | In the prepared copy                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| Tells the agent of each reply that was cut off to continue. **Uses your plan**                                                                                | Nothing to continue                                                   |
| Sends the first message of a new thread, if it was not sent yet and is under 5 minutes old                                                                    | Taken out                                                             |
| Asks a model for titles that were wanted                                                                                                                      | Cancelled                                                             |
| Asks a model how the last reply of each unread thread ended, one short question for each. **Uses your plan**                                                  | Written down as "Not checked"                                         |
| Takes snapshots that were missing: writes into the Git folder of the project                                                                                  | Cancelled                                                             |
| Finishes "Edit from here": can put back files in the real folder                                                                                              | Cancelled                                                             |
| Finishes removing worktrees: **deletes real folders**                                                                                                         | The list of them is not copied                                        |
| Holds other waiting messages until you send them                                                                                                              | Taken out of the queue                                                |
| Makes the links in the folder of a Codex account with only its own sign-in                                                                                    | The same: your normal app makes the same links                        |
| Starts Codex and Claude shortly to ask for version, models and limits, and again every 5 minutes for some. No message is sent and nothing of the plan is used | The same                                                              |
| Moves threads to the Archive after a quiet week                                                                                                               | The same, in the copy                                                 |
| Deletes pasted keys after a day and uploads that were never sent                                                                                              | The same, in the copy                                                 |
| Reads the review of T3 Code updates and their queue from GitHub, and sends choices that wait                                                                  | Reads the same. The folder `upstream` is not copied, so nothing waits |

The Rust server has no scheduled tasks, no going on after a limit, no clean-up of worktrees by age, no automatic pull and no
workflows. They are turned off in the copy as well, in case the TypeScript server ever opens it.

When a reply of the trial itself is cut off because you close the window, it goes on at the next start, as in your normal app.

## How it was tried

`trial/prepare-trial.check.mjs` makes threads that work, wait, ask and hit a limit, a due scheduled task and a removal, all with
stand-ins for the agents, ends the server by force and starts it on both copies. In 60 seconds the agents of the prepared copy got
no message. Those of a plain copy got the replies that were cut off and a title, and the plain copy deleted the worktree. The files of the
original had the same content and time before and after. On Windows only the copying was tried, in Wine with a server that was closed.
It was never tried with real data.
