# Notes of the Rust only version

Job: `trial/RUST-FULL-JOB.md`. These notes are for the next session that goes on from here.

- 24 Dec 2026, 17:20 UTC: work started, push check.

## Trying agents in the cloud: only through `tools/clean-room.sh`

Start every server for a test with `rust-ui/tools/clean-room.sh <work folder> <command>`. A changed
PATH is not enough, because the servers ask a login shell for it.

**This went wrong once:** on 24 December, 17:26 UTC, the TypeScript server was started with only a changed
PATH, and two test messages ("approve this") were answered by the real Claude with the access of the
sandbox. The other tries ended at the start of the program. The server was stopped and its test data
deleted. The tool above was written after that; it refuses to start when it finds a real agent.
