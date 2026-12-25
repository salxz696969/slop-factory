# The last fixes are shared (25 December, 17:35)

For the session that works on `cloud/rust-full`: this commit comes from the laptop session. **Go on, do not stop.** Only the split of the work changed, to be faster.

- You: point 1 (usage limit of Codex) and point 2 ("Edit from here" for Claude), then merging and the Windows build.
- `cloud/rust-full-small`: point 3, the small differences. Leave it out from now on, but push what you already finished.
- `cloud/rust-full-goal`: points 4 and 5, `/goal` and "Move to project...". Leave them out.
- After points 1 and 2: push, run the checks and publish a build on `cloud/rust-full-build`. Then wait for the two branches. Each has a commit that starts with "Ready to merge:" when it is done. Merge them, run the checks and publish again. If one is not there after 45 minutes, publish without it and say so.
- Delete this file with the last merge.
