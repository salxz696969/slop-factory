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
