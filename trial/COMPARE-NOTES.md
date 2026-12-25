# Compare notes

Job in `trial/COMPARE-JOB.md`, on branch `cloud/rust-compare`. Item 3 (measuring) was written by another agent in `trial/measure*` and extended here. Item 4 (fixing the Rust server) is for the session on `cloud/rust-app`, and for this one when that is quiet. `cloud/rust-app` was merged here at `cecc092f`; what is fixed here since then (`core/handoff.rs`, the older threads of the Archive in `shell.rs`, and errors in `core/runs.rs`) is not on that branch yet, so merge this branch there.

## How to compare

Setup: `npm i node@26.15.1 vite-plus@1.9.0` in a folder outside the repo, both on `PATH`, then `CI=true vp i`, and `cargo build --release` in `rust/`. Then:

```sh
trial/compare/sandbox.sh node trial/compare/run.mjs            # everything, about 13 minutes, so run it in the background
trial/compare/sandbox.sh node trial/compare/run.mjs 07- 13-    # some files of trial/compare/steps
trial/compare/sandbox.sh node trial/compare/serve.mjs          # stays open, for small scripts of your own
```

- `sandbox.sh` is for the cloud. It covers the real `claude` with the stand-in and takes the network away, so no real agent can start. Never leave it out in the cloud.
- The made-up data is made once with the TypeScript server and kept in the compare folder (`COMPARE_ROOT`, default `slop-compare` in the temporary folder). `--fresh` makes it again.
- `report.md` and `shots/` land in the same folder. A picture `shots/<name>.png` has TypeScript on the left and Rust on the right, with boxes around what differs.
- Each file in `steps/` is named after its item in `GOAL.md`; 16 and up are extras. A file with `options.alone` runs by itself, because it changes what others see.

What is left out: ids, times, ports, folder names, the clock, memory and CPU in the bar at the bottom, messages about threads of other steps, and the lines in `KNOWN` of `steps.mjs`, which are on every screen and stand in the list once.

## State

Everything in `steps/` was compared for both versions on 25 December: the Rust server of `5875690d` on this branch, and the Electron app of `1e2ed0cd`. All 36 files ran. Of the Electron app of `1c986af3`, which is the published one, only `02-lists`, `04`, `09`, `10`, `11-files`, `13-restart`, `15` and `21` ran. Only `30-browser` stops, because today's app cannot download its browser there. The usual next step after a merge of `cloud/rust-app`: build, run everything, and bring `DIFFERENCES.md` up to date. After that, what stands under "Not compared yet" in the list.

## What to know

- **Electron:** build it in a checkout of `cloud/electron-app` (`CI=true vp i`, `node scripts/ensure-electron-runtime.mjs` in `apps/desktop`, `vp run build:desktop:bundle`, about a minute), then `COMPARE_WITH=electron ELECTRON_APP=<that checkout> trial/compare/sandbox.sh node trial/compare/run.mjs`. It has one window and one profile, so its steps run one after another, about 15 minutes.
- **Faster:** two halves can run at the same time, each in a checkout of its own (Vite allows one server for each folder) and with its own folder mounted at `/tmp/slop-compare`. `COMPARE_WORKERS=1` then keeps the computer from getting so busy that the pictures differ by chance.
- **Is it real?** Run a step again before it goes on the list. Under load one side is sometimes a moment behind. What is the same in Electron but not in Rust is the server's doing.
- When a step finds nothing, look at its picture once. `19-edit` first stopped at a question on the screen and so looked the same on both.
- Do not end `run.mjs` with `timeout`: it only ends the outer program, and the servers go on.
