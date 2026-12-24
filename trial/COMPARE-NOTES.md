# Compare notes

Job in `trial/COMPARE-JOB.md`, on branch `cloud/rust-compare`. Item 3 (measuring) is done by another agent in `trial/measure*`, and item 4 (fixing the Rust server) by the session on `cloud/rust-app`. What is left here is the comparer and `trial/DIFFERENCES.md`.

## How to compare

Setup: `npm i node@26.15.1 vite-plus@1.9.0` in a folder outside the repo, both on `PATH`, then `CI=true vp i`, and `cargo build --release` in `rust/`. Then:

```sh
trial/compare/sandbox.sh node trial/compare/run.mjs            # everything, about 10 minutes, so run it in the background
trial/compare/sandbox.sh node trial/compare/run.mjs 07- 13-    # some files of trial/compare/steps
trial/compare/sandbox.sh node trial/compare/serve.mjs          # stays open, for small scripts of your own
```

- `sandbox.sh` is for the cloud. It covers the real `claude` with the stand-in and takes the network away, so no real agent can start. Never leave it out in the cloud.
- The made-up data is made once with the TypeScript server and kept in the compare folder (`COMPARE_ROOT`, default `slop-compare` in the temporary folder). `--fresh` makes it again.
- `report.md` and `shots/` land in the same folder. A picture `shots/<name>.png` has TypeScript on the left and Rust on the right, with boxes around what differs.
- Each file in `steps/` is named after its item in `GOAL.md`; 16 and up are extras. A file with `options.alone` runs by itself, because it changes what others see.

What is left out: ids, times, ports, folder names, the clock, memory and CPU in the bar at the bottom, messages about threads of other steps, and the lines in `KNOWN` of `steps.mjs`, which are on every screen and stand in the list once.

## Now

Night of 24 December (UTC), third session: merged `cloud/rust-app` at `079932d2` and is comparing everything again. After that `cloud/electron-app`.

## State

Rust server of `10e80020` compared with every file in `steps/`, in three runs. Each file ended without `FAILED`. The usual next step after a merge of `cloud/rust-app`: build, run everything, and bring `DIFFERENCES.md` up to date. After that, what stands under "Not compared yet" in the list.

When a step finds nothing, look at its picture once. `19-edit` first stopped at a question on the screen and so looked the same on both.
