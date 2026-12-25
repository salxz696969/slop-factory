# The last fixes are shared (25 December, 17:36)

These notes come from the laptop session. **Whoever works on one of these branches: go on, do not stop.** Only the split of the work changed.

- **`/goal` is dropped.** The owner does not use it. Stop working on it, and do not merge any part of it.
- `cloud/rust-full`: point 1 (usage limit of Codex) and point 2 ("Edit from here" for Claude), then merging and the Windows build. Points 3 to 5 are not yours any more, but push what you already finished.
- `cloud/rust-full-small`: point 3, the small differences.
- `cloud/rust-full-goal`: only "Move to project...", and only if it is safe and quick.
- For `cloud/rust-full` after points 1 and 2: push, run the checks and publish a build on `cloud/rust-full-build`. Then merge `cloud/rust-full-small` when it has a commit that starts with "Ready to merge:", and `cloud/rust-full-goal` only if it is ready by then too. Run the checks and publish again. Do not wait for `cloud/rust-full-goal`.
- Delete this file with the last merge.
