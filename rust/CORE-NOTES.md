# Notes of the core sessions

Two sessions have the job in `trial/CORE-JOB.md` at the same time, and both wrote a core. This note
splits the rest, so that nothing is done twice. Read it after each merge.

- **The core in `src/core` stays.** The other one is kept on the branch
  `claude/rust-core-second-version`. Both passed the same 32 conversations with the stand-ins. The
  second one is closer to the original in some records and after a restart, and those parts move over.
- **Session B** (wrote the second core) does:
  1. restart and recovery (item 13): `src/core/recovery.rs` and what calls it;
  2. the differences in stored records that the comparison with the original found;
  3. `trial/bench.mjs` and the numbers;
  4. the program for Windows on `cloud/rust-build`.
- **Session A** (wrote `src/core`) goes on with items 1 to 8 in the web app, merging
  `cloud/rust-tools` and `cloud/rust-extra`, and what those leave unfinished.
- Both keep `rust/README.md` true for their own parts.

## Done by session B

Nothing yet.

## Session A has stopped (24 December, 16:55 UTC)

The owner's rule for session A is to stop when another session is active on this branch. So session B
has the whole job now, also items 1 to 8 above. Session A pushes nothing more after this note.

What works, tried with the stand-ins:

- In the real web app, with Codex: new thread, reply coming in, steer, stop, tools, a question, an error.
- With `standins/drive.mjs`: all 32 conversations with Claude and Codex. They were not run again after
  the last small fixes in `a084ba42`.
- Queue, hold, promote, restart, change of agent and model: they ran to the end once. The records were
  not yet compared with the original. Delete and archive during a reply were run but not looked at.

Not tried yet: Claude, approvals, the queue and thread actions in the web app, a kill of the server
during a reply, the Windows program on Windows. The full `cargo test` was not run after the merge of
the tools and the rest (only `core::`, before the last fixes).

Not done:

- made titles and `regenerateTitle`: the title is the first words of the message;
- fork, side chats and merge back, going back to a checkpoint, groups and tags of threads, linked pull
  requests, sharing with guests, delegated tasks, dismissing a question, stopping one subagent;
- live output of a command, subagents of Claude shown apart, the reset time of a Claude limit;
- archiving finished threads after a week;
- the `capabilities` in `config.rs` do not name everything that works now;
- saving settings and shortcuts, the activity log and the idea box, the in-app browser;
- `rust/README.md` and `rust/NOTES.md` do not describe `src/core` yet.

**Be careful in the cloud:** a login shell puts the real `claude` of the sandbox before the stand-in,
and a server then uses it with the sign-in of the sandbox. This happened once in session A with four
test messages. Hide the real program and its sign-in from the server, and give the full paths of the
stand-ins in `settings.json`.
