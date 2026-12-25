# Group Context: points 4 and 12

Notes of the group that builds the size of the context window on the message box, and the tips above it.

## State

- Point 4, size of the context window: done.
- Point 12, tips above the message box: not begun.

## Point 4: the size of the context window

The ring in the message box says how much is used and of what, as in "4% of 272k". With less room it says only the percentage, then it is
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
