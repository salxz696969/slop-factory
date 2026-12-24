# Notes of the core session

The core (`src/core`) and what `cloud/rust-tools` left open are done as far as `README.md` says.
`NOTES.md` explains how it is built. The branch `claude/rust-core-second-version` keeps another core
that was written at the same time; what it did better is in this one now.

What the next session could do, in the order the owner would miss it:

1. Commit, push and pull with a button, and pull requests.
2. The tools for agents: `extra/agent_tools` has the endpoint, but `claude.rs` and `codex.rs` do not
   tell the agents its address yet. `EXTRA-NOTES.md` says how.
3. Going back to a checkpoint: `extra/checkpoints` can do it, the command `checkpoint.rollback` is
   missing in `core/commands.rs`.
4. Searching inside a thread, copying a thread, side chats, groups and tags.
5. The in-app browser.
6. Signing in to accounts, usage limits.
