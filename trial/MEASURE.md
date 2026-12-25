# Measure Slop Factory on Windows

Use Node 26 (check with `node --version`), Windows PowerShell and the installed Chrome. There are no packages to install for the measuring tool. The two web versions need an existing checkout with the app's dependencies installed. It never builds anything.

**Start times from before 25 December are wrong for today's app and for Electron:** about 5 seconds too long. The original asks `codex app-server --help` at each start, and the stand-in did not end, so the server waited until its limit of 5 seconds. Rust does not ask. The stand-in answers now. The 9.7 seconds of Electron on the laptop were such a start, so about 4.7 are left. Measure again before you compare start times. The other numbers are not touched by this.

## Get the programs

```powershell
node trial/get-programs.mjs
```

This fetches the Rust server, Electron and Rust only from their build branches, checks their SHA-256 and puts them in `trial/programs`, which Git ignores. Add `rust`, `electron` or `rust-only` to fetch only one. Close the program first. The report names the commit of each program.

## Run it

From the top of this worktree, run this first. It tries each available version once and reports absent programs.

```powershell
node trial/measure.mjs --quick --missing trial/MISSING.md
```

For a quick comparison with the owner working on the laptop, use `--headless` if the Chrome app windows should stay out of the way. Use the same choice for every comparison. Headless Chrome has different graphics and window costs, and it ignores the Windows text size that real windows follow, so use real windows for final numbers.

Individual versions:

```powershell
node trial/measure.mjs --version typescript --quick --missing trial/MISSING.md
node trial/measure.mjs --version rust --quick --missing trial/MISSING.md
node trial/measure.mjs --version electron --quick --missing trial/MISSING.md
node trial/measure.mjs --version rust-only --quick --missing trial/MISSING.md
```

The best comparison is one invocation that includes all available versions. It creates one fixture and uses a fresh copy for each run. Separate invocations generate different IDs and possibly different startup state.

The full measurement defaults to five runs per version. It takes at least 65 minutes per run, plus startup, streaming and terminal tests. The hour test sends one reply roughly every minute when streaming works. Otherwise the extra hour is measured as idle and labelled accordingly.

```powershell
node trial/measure.mjs --missing trial/MISSING.md --matched
```

`--matched` also measures a TypeScript variant with prompt suggestions, workflows, background compaction, the MCP gateway and guest sharing switched off. It retains the regular TypeScript measurement. Check the current missing list to see whether these settings still correspond to differences. Some of these settings are already off by default. Other missing server services cannot be disabled through a setting.

To check how repeatable the tool is, run the same version twice. The self-check table gives the absolute difference and the percentage relative to the middle of the two measurements. Small differences are expected. An incomplete run supplies no value for its failed workload.

```powershell
node trial/measure.mjs --version typescript --quick --self-check
node --test trial/measure.test.mjs
```

Other options:

- `--runs 3` changes the count. Quick mode defaults to one run per version and shortens idle to 12 seconds, tries one nine-second stream, and skips the terminal and hour tests. It aims for about a minute including startup, with additional time if Vite is cold. The five-run full mode alternates and rotates the version order.
- `--data <folder>` uses an already-made, stopped, synthetic fixture. Point it at the folder containing `statev2.sqlite`, or its parent containing `userdata`. It must have a thread with ID `bench-long`, at least 100 turns, and its project and worktree paths must be inside the fixture's synthetic trial directory. Never supply the owner's data, even if it was renamed.
- `--save-data <new-folder>` keeps the made-up data, so later runs can use it with `--data` and skip making it. The threads in it were last used a day before it was made. After a week the servers archive them at the start, so make it again then.
- `--app-root <installed-checkout>` specifies the checkout supplying the TypeScript and web source and installed dependencies. The default looks for installed dependencies in this checkout, otherwise the usual sibling Slop Factory checkout outside the worktrees directory.
- `--chrome <chrome.exe>` overrides Chrome discovery.
- `--out <new-folder>` saves the two reports into a new folder in this worktree or temporary storage. By default the tool prints the report directory in its own temporary folder.
- `--config <json>` uses an edited copy of the version descriptions. Only use configurations that launch trial programs and bind loopback.
- `--missing <file>` accepts a Markdown inventory for Rust, or a JSON object keyed by version ID, with a short string or array of strings for each version. For example, `{"rust":["No provider execution","No terminal"],"electron":["No file viewer"]}`. The column heading and each number refer to the matching entry in the report. Long inventories appear in full in the Missing features section. Without a supplied list the report says that the missing features were not supplied.

The reports are `measure.json` (including every sample, process ID, parent ID and phase) and `measure.md` (the table). They are updated after every run. No pairing links, cookies, message text or shell output are included. Generated data, profiles, source copies and intermediate sample files are removed after the run and report are finished.

## Four versions

[measure-versions.json](measure-versions.json) specifies the executable, arguments, per-process environment, port, ready URL and job role. The server, web and Chrome debug ports are 15071, 15072 and 15073 by default. All configured ports must be within 15000–15999; the tool checks availability and checks that the launched job owns the listening process before using it.

| ID         | Programs                                                                                  | Ready and window observation                                              |
| ---------- | ----------------------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| typescript | Node running `apps/server/src/bin.ts serve`, Vite through its development API, Chrome app | HTTP environment descriptor, Vite, then Chrome DevTools                   |
| rust       | `trial/programs/rust/slop-factory-server.exe`, same Vite and Chrome                       | Same HTTP and UI observations                                             |
| electron   | Packed `trial/programs/electron/Slop Factory.exe`                                         | Window with its own server, HTTP readiness and DevTools                   |
| rust-only  | `trial/programs/rust-only/slop-factory.exe`                                               | Window with the server inside, HTTP readiness and its own `--status-port` |

The packed Electron app signs in with the token of its own bridge, and gets none of the development settings: `VITE_DEV_SERVER_URL` would switch it to development with a DevTools window. The Rust only app needs a build from `dbf78fb4` or later, which knows `--status-port`. It cannot open another thread over that port, so its window stays on the long thread while replies come in: the drawing of the reply is not in its numbers for those phases, and the report says so. An absent executable is reported as **not there** with no measurements. An executable with a pending configuration is reported as **configuration pending**.

To add a version, edit only its JSON entry. Specify its actual executable, args, data and profile options, loopback ports, environment and ready endpoint. Remove the `pending` description once those details are known and tested. The common environment supplies an isolated `T3CODE_HOME`, `T3CODE_PORT`, loopback host, temporary Windows home, temporary AppData, temporary directory, restricted PATH, provider homes, and Vite proxy settings. Process-specific `env` values are also accepted. The placeholders `{repo}`, `{app}`, `{installed}`, `{home}`, `{data}`, `{profile}`, `{node}`, `{chrome}`, `{chromeDir}`, `{origin}`, `{server}`, `{web}` and `{debug}` expand to paths, ports or an origin for the run.

For Electron, use the real window's CDP port and the actual server's ready endpoint. Specify a fresh Electron user data folder in the arguments or environment. If the backend is started inside the Electron job, the server listener's PID identifies it. If the listener and window share one process, that process is counted as window/server combined and the separate server number is unavailable.

For a native Rust window, the descriptor's HTTP interface is a small future measurement bridge that needs to be implemented by that app. It must bind only inside the named trial ports. The ready endpoint should answer once the backend/core accepts requests. The UI bridge must return `{"visible":true}` from `ui.ready` only when actual thread rows are shown, accept a POST at `ui.open` to open the long thread, and return `{"visible":true}` from `ui.state` only when its messages are rendered. A `ui.session` URL can return an isolated browser-style session cookie in `{"cookie":"..."}` for the common WebSocket workload driver. The native UI visibility of a streamed reply would need a corresponding bridge; until then the tool measures completed replies in SQLite. The runner already handles these ready/visible endpoints and the common workload protocol, so the app can supply them through its descriptor.

## What is measured

| Number                            | Meaning                                                                                                                                                                                                                                                                                                                                                                                                              |
| --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| serverMs                          | Time from first process launch until an HTTP response from the server's environment endpoint. The owner of the listening port is checked. The TypeScript runtime file must also confirm the run's port and PID.                                                                                                                                                                                                      |
| listMs                            | Time from that same start until a thread row is rendered in the application's list. Includes web server startup, browser startup, fresh pairing and client work.                                                                                                                                                                                                                                                     |
| longMs                            | Time from selecting the long thread until one of its most recent actual message IDs renders. A direct client-side route is used if the row is hidden by a collapsed group.                                                                                                                                                                                                                                           |
| later start serverMs, listMs      | The same two times when the program starts a second time on the same data and window profile, as in daily use. The first start has a new profile and empty caches.                                                                                                                                                                                                                                                   |
| Private MiB                       | The process's private committed memory, as Windows reports it. Includes private virtual memory that may be paged out.                                                                                                                                                                                                                                                                                                |
| Working set MiB                   | Physical RAM currently resident for the process, including shared pages. Summing process working sets can count shared pages more than once.                                                                                                                                                                                                                                                                         |
| CPU ms                            | User plus kernel CPU time, summed across processes. 1000 CPU ms/s is about one fully occupied logical CPU. Multi-core work can exceed that.                                                                                                                                                                                                                                                                          |
| Write MiB                         | Windows process I/O write transfer counts. Includes writes to files, pipes and other I/O handles. It is not a count of physical SSD writes.                                                                                                                                                                                                                                                                          |
| Write bytes/message               | Total job write count change during a completed streaming phase, divided by the number of completed replies. Includes the visible client, server, provider and helpers.                                                                                                                                                                                                                                              |
| Last reply / last visible word ms | From dispatching the workload until all measured replies are complete in SQLite, or until the first reply's actual final word is confirmed in the selected thread after the replies complete.                                                                                                                                                                                                                        |
| Disk MiB                          | Sum of logical file lengths for the named program parts. The dev version shows source, Node, shared workspace packages and the installed dependency store separately. The Rust server shows the actual release executable. Packed programs use their installation folder. Shared dependencies overlap and dev source plus dependencies is not a release installation. Hard-linked files can be counted at each path. |
| Hour private change MiB           | Difference between the middle of the first and last five complete memory samples of the hour. This is evidence of growth, not proof of a leak.                                                                                                                                                                                                                                                                       |

Memory in each phase is the middle sample and the highest sampled value. Idle is measured after opening the long thread. Full streaming tests start 1, 3 and 10 replies, each requesting 300 deterministic words at 30 ms intervals, in separate threads, with one selected in the Chrome window. A concurrency level counts only if all replies finish, the requested number are observed running at once, and the stand-in PID is observed. The terminal test sends a Windows cmd loop printing 10,000 lines and waits for its last numbered line. If the underlying action is missing, the row is unavailable and the reason is in the run status.

A Windows Job Object is created for each root process before it can run. The sampler asks Windows for the PIDs in only those jobs and reads their parent IDs and creation times. It keeps the last observed counters when processes exit, so a child still belongs even if its parent has gone. The Chrome job is the window group, including renderers and GPU processes. The server root is the server group. Its other descendants and Vite are helpers, except the stand-in agent processes and their children and the terminal shell and its children. Server family combines server and its own helpers, excluding agents, shells, Vite and Chrome. The all group includes every measured job. A separate native server's descendants can be counted as helpers where its identity is available.

Job-wide CPU and I/O use Windows cumulative job accounting, which also includes jobs' short-lived processes. Per-role CPU and I/O use sampled process counters and can undercount short-lived processes or the work between the last sample and exit. The report exposes complete memory sample percentage. Only samples with all active job processes observed count towards memory figures; peaks can still miss a short spike. The sum of the exact job CPU/I/O counters is the better total.

## Isolation and costs

The tool refuses paths named `.t3` or `.slop-factory-dev`, including paths below them, case variants and directory links resolving into them. It takes only the stopped synthetic SQLite fixture and ordinary attachments. It copies the database and any WAL to private staging before using SQLite backup so SQLite never opens the original for writing. It creates new settings, fresh server pairing state and a fresh Chrome profile for every run.

With no `--data`, a temporary TypeScript server creates one finished synthetic thread using the existing Codex stand-in. The existing `rust/bench/make-data.mjs` then creates 300 short threads and one 400-turn thread. They are dated a day ago, and 280 of the short ones are in the Archive already, as in daily use. When the data is copied for a run, the path of the "My laptop" folder inside it moves along. The temporary server is stopped before measuring. Only the resulting synthetic database is used, with an empty secrets folder supplied to make-data. The existing stand-in protocol and dispatch shape from `rust/standins/drive.mjs` are reused. For this comparison Codex is the fixed workload agent. The Claude stand-in is available as a launcher but its provider is disabled, as are the other real providers. All Codex runs use an explicit local stand-in launcher and fresh home; the tool checks its start record against the job PID. There is no real sign-in.

The web source is copied from tracked files in the installed checkout to temporary storage, excluding environment and credential files. Dependency junctions point at the existing installed packages, with workspace packages redirected to the temporary source tree. Vite's config, generated files and caches live in that tree or the run's temporary folder. No full build or installation is performed. The TypeScript and Rust web versions use the identical dev web source and options. This is a comparison of the owner's current source setup against the release Rust server, not a comparison of four release installations.

One long-lived PowerShell process uses native Windows process and job counters. Samples are taken roughly once a second, with additional samples at phase boundaries. No PowerShell is spawned per sample. The report supplies the sampler's private and working-set memory, milliseconds spent capturing a sample, CPU milliseconds per second, and the Node driver's working set and CPU use. The initial helper compilation, data copying and dependency sizing are outside the startup timer. Readiness and rendered DOM checks poll roughly every 100 ms, so small startup differences below that resolution are uncertain. A DOM element with layout confirms client rendering, with some delay before pixels reach the display. The counter overhead has not been measured on this laptop in a real app run yet.

Only one version runs at a time. There must be at least 2.5 GiB free before starting, and sampling stops and closes the jobs if available memory drops below 1 GiB. Ctrl+C and errors close the supervisor and its job handles. Windows terminates the members of those jobs, without a machine-wide process-name search or a kill by port. A server, Chrome process or shell that cannot be contained in a job must fail rather than be measured unsupervised. Allow for roughly one sample interval plus the time Windows takes to terminate the job.

The order rotates between rounds to reduce cache bias. The tool leaves Windows disk caches alone. Other laptop work, antivirus, Vite transforms, cache temperature and GPU behavior can still change numbers. Compare the ranges and use the self-check before interpreting a small difference. A green measurement does not establish feature parity. Consult the missing list for each number, especially idle memory and startup.

## Numbers from the cloud

25 December, Linux, 4 cores, three runs each with `--quick`, the middle one with the lowest and highest. Nothing else ran. **They show the direction, not what the laptop will show:** it was not Windows, there was no graphics card, and the idle phase was only 12 seconds. Today's app at `5875690d`, the Rust server at `5875690d`, Electron at `1e2ed0cd`, Rust only at `a2408814`.

|                                        | Today's app        | Rust server        | Electron         | Rust only        |
| -------------------------------------- | ------------------ | ------------------ | ---------------- | ---------------- |
| First start, until the thread list     | 25.1 s (23.6-25.3) | 24.7 s (22.9-27.5) | 3.7 s (3.5-4.3)  | 0.34 s           |
| Second start, until the thread list    | 23.1 s (22.7-24.4) | 21.5 s (20.4-24.8) | 3.3 s (3.2-3.7)  | 0.24 s           |
| Second start, until the server answers | 3.9 s (3.7-4.2)    | 0.13 s             | 2.5 s (2.4-2.8)  | 0.11 s           |
| Opening the long thread                | 735 ms (578-741)   | 559 ms (519-673)   | 510 ms (452-574) | 107 ms (105-108) |
| Memory at rest, everything             | 1,763 MB           | 1,382 MB           | 666 MB           | 142 MB           |
| of which the server                    | 364 MB             | 27 MB              | 261 MB           | in one program   |
| of which the window                    | 734 MB             | 701 MB             | 394 MB           | in one program   |
| Memory during one reply, everything    | 1,758 MB           | 1,405 MB           | 705 MB           | 159 MB           |
| Processor at rest                      | 15% of a core      | 7%                 | 8%               | 2%               |
| Processor during one reply             | 72% of a core      | 56%                | 62%              | 20% (see below)  |
| Written for one message                | 4.5 MB             | 6.7 MB             | 4.7 MB           | 6.3 MB           |

- **Today's app and the Rust server run the screens from source,** as on the laptop. Vite, which does that, takes about 660 MB and nearly all of the start. Electron has the same screens ready-made. So most of the gap between today's app and Electron is not Electron, but the ready-made screens. Today's app with a finished build of its screens was not measured.
- **Rust only** did not draw the reply, because its window cannot be told to open that thread. Its screens and its server also do less than the others, see `DIFFERENCES.md` and `rust-ui/NOTES.md`.
- Memory is the private part. The agents are in it, the same stand-in for all.

## How it was checked

- **On real Windows,** by the laptop session on 24 December: today's app and the packed Electron app of that time.
- **On Linux,** in the cloud on 25 December: all four versions, each from start to finish with `--quick`, with an idle phase, a streamed reply and the second start. `measure-linux.mjs` takes the place of `measure-windows.ps1` there. It is only for trying the script: `ELECTRON_APP` names a built checkout of `cloud/electron-app` and `RUST_UI` the folder `rust-ui` of a built `cloud/rust-full`. Run it through `trial/compare/sandbox.sh`, with a virtual screen and `--chrome`.
- **Not tried on Windows yet:** `get-programs.mjs`, the Rust only program and the second start. The terminal test and the hour were not run in the cloud.
- `node --test trial/measure.test.mjs` runs the checks without programs.
