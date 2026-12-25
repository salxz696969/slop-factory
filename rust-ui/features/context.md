# Group Context: points 4 and 12

Notes of the group that builds the size of the context window on the message box, and the tips above it.

## State

- Point 4, size of the context window: done.
- Point 12, tips above the message box: done.
- The group is ready. The last merge of `cloud/rust-features` was `acb33c79`, and all checks passed after it.

## Point 4: the size of the context window

The ring in the message box says how much is used and of what, as in "4% of 272k", where the size is small and gray like the effort. With less room it says only the percentage, then it is
only the ring; it never goes away. It is there before the first message too. A click opens the sizes: the recommended one, the largest (or
the other one that the model comes in), and a field for an own number ("300k", "0.5M", "300,000"; a small number alone means thousands, as in
Claude Code). A number that the model cannot do is refused with the range that it takes. The palette has "Change the context window".

- **Where the numbers come from.** Claude: `model-manifest.json` for the sizes, and for the recommended one the documentation of Claude Code:
  since 2.1.334 its models with a million tokens summarize near 400k by themselves ("auto"); before that, at the full million. Codex: the list
  that Codex keeps in its own folder (`models_cache*.json`), and without it the list in the source of Codex (`models-manager/models.json`).
- **How it reaches the agent.** The choice is an option of the model selection, `contextLimit`, so it is stored with the thread and each run
  without a change of the contracts, the protocol or the database. Claude gets `autoCompactWindow` and the variable that ranks above it. For a
  model that comes in two sizes the server takes the one that has room. Codex gets `model_context_window`, which it reads only when it opens
  a conversation: the server lets Codex close it, waits for that, and opens the same conversation again.

### Choices

- At least 100k tokens. Claude Code takes no less; Codex names no limit, but would summarize again and again.
- "Recommended" sends nothing, so a later version of the agent decides anew. An account with a size of its own shows that as "Set for this account".
- The percentage is of the chosen size. What Codex reports is 95% of it, because it keeps a rest for itself.
- An own size stays with its thread: a new thread does not take it over. Another model of the same maker keeps it if it can do it.
- Another size counts from the next message on. A command that Codex left running in the background ends when it opens the conversation again.
- A model that is in none of the lists shows what its agent says and offers no sizes.

### On the laptop

1. The recommended size of the models in use, against `/autocompact` in Claude Code.
2. A size of 100k in a chat that holds more: the next message summarizes first.
3. The same with Codex, and that it still knows what was said before the change.

## Point 12: tips above the message box

One quiet line above the message box of the main chat, also on the page for a new thread, as in "Show or hide the terminal  Ctrl+J  14 times
with the mouse lately". `rust/src/tips.rs` has the list of the commands and counts them, `src/tips.rs` chooses and draws.

- **From counts, without AI.** A command that was done at least 5 times in the last two weeks without its keys, and at most a third as often
  with them. The keys are those that the person has now. After these come the tips of the model, and then useful things that were never used.
- **From the AI.** At most once in 24 hours, with at least 40 new commands in the log, when no reply runs, and when the account for titles is
  signed in and below 95% of its limits. It gets the list of commands with names, keys, counts, and which one often follows which.
  `only_counts_of_known_commands_reach_the_model` watches that nothing else gets in. An answer with an unknown command is thrown away as a
  whole, and a reason that names keys is left out.
- **Behavior.** A click does what is harmless and explains the rest. The cross puts a tip away for good; so does using the keys three times.
  Another tip comes 6 hours after the last one at the earliest, never with words in the box, during a reply or in the 2 minutes after one.
  Its room is always there, so nothing jumps. It is hidden beside attached files, waiting messages and questions of the agent, and gives its
  room to limits, replies, edits and small windows. Tab never stops at it.
- "Turn tips off" and "Turn tips on" in the command palette. While they are off, nothing is counted for them or sent.
- What was put away is in `tips.json` beside `window.json`, the last answer of the model in `suggested-tips.json` beside the log.

**The log.** Before this only shortcuts were logged, and few clicks. Now buttons, menus and the command palette log the command without
keys, and Alt+0, 2, 3 and 4 with them. **A new button for something that has a shortcut must call `log_command(name, None)`**, and a new command
that is worth a tip belongs in `COMMANDS`. The activity page and the header of `log.rs` say what goes to the account of the owner.

### Choices

- Old logs hold hardly any clicks, so the first tips are about things that were never used, until there are enough new clicks.
- A side chat has no tips. A tip about the floating chat of point 6 is missing: add its command to `COMMANDS` when it is merged.
- Opening a view by its button or letter counts as the command that shows or hides it.

### On the laptop

1. Open the terminal or the changes with the mouse a few times, and start the window again: a tip with the keys comes.
2. The cross, then a restart: that tip stays away.
3. After a day of work: a tip in the words of the model. It was tried here with a stand-in only.

## New shortcuts

None. New commands without keys, which can get some in `keybindings.json`: `composer.context` and `tips.toggle`.
