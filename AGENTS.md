# Slop Factory

Slop Factory is the owner's personal fork of T3 Code. The rules in this section override the upstream guide below.

- **This app is tailored to one person, its owner.** Build what the owner asks for, not what a general audience might want. When the owner has no use for something, remove it instead of adding a switch: they change the source when they want something different. Choices so far: dark only, no light mode; one short Settings page; a permanent "Home" tab first on the left ("My laptop" in the web app), for general questions and work anywhere on the laptop, with every project in its own tab, which can be moved and closed; four thread groups in the order Recently done, Needs my input, Working and a gray Archive, closed at each start, which threads enter after the owner has read a done one for 10 seconds, with Ctrl+Shift+S or after a week; only what is really done is under Recently done, and what stopped, failed, asks or is not finished needs their input; Ctrl+Tab lights the rows of the list without a window of its own, first the thread that was open before and then down the list; each group is a panel in its own color that brightens while its thread is open, with the open thread brightest and hover in the same color: only Archive is gray. Do not bring removed things back, including during an upstream update. The owner has asked for four of them again, in a minimal form: the in-app browser, the file viewer, the terminal at the bottom, and diffs for review.
- **Push every change without asking.** The owner wants the GitHub repo to always match the working app. After each finished, working change, commit to `main` and push to `origin` yourself. Several agents share this checkout, so stage only your own files by name. Never push to `upstream`.
- **The phone uses this project's web page.** The two native phone apps and all TypeScript packages were deleted on 26 December 2026. Commit `60dd8dd8` is the last one that has them. The Rust server serves the new phone page from `rust/phone/`. Use Tailscale Serve to reach it from the iPhone. The official T3 Code phone app is unsupported.
- **Keep internal names.** Package names (`@t3tools/*`), `~/.t3`, `T3CODE_*` variables and component names stay as they are, so upstream updates merge cleanly. Only visible text and artwork say Slop Factory.
- **The repo is public.** Never commit secrets, personal details or T3 logos. Commit with the GitHub no-reply email that this checkout is set to use. See [TRADEMARK.md](TRADEMARK.md).
- **After an upstream update, check for new T3 names and logos** in visible text and artwork. Keep names of real T3 services (T3 Connect, T3 Chat, the T3 Code phone app, T3 Code for GitHub). `apps/web`, `apps/server`, `apps/desktop`, `apps/marketing`, `apps/docs`, `apps/mobile`, `apps/mobile-nitro`, `packages`, `native`, `infra`, `evals`, `patches` and `oxlint-plugin-t3code` stay deleted.
- **GitHub Actions runs one workflow only,** `.github/workflows/build.yml`: it tests the Rust app, builds the program for Windows and for a Mac and, on `main`, publishes them as a release. Never bring back the workflows of T3 Code; after an upstream update, delete those that came with it.
- **No full frontend builds** on the owner's laptop. Use targeted tests.
- **Skip upstream-only process:** PR descriptions, all-client parity and translations are not required for personal changes.

## The app on the owner's laptop

The owner works in the Rust app only. The web app, its server and its two copies ("Slop Factory" and "Slop Factory Dev") were deleted on 26 December 2026. Commit `51b2f334` is the last one that has them.

- **Change the code in this folder,** `D:/UserData/Coding/slop-factory`. The program itself is in `~/.local/share/slop-factory`. Replace it only when the owner asks.
- **The data of the app** is in `~/.slop-factory-rust-full/userdata`. Never start a trial on it, and never clean it up. `~/.t3` holds the old threads: only read it.
- **Read the owner's ideas and activity** when they ask to improve the app. Both are in the data folder.
  - `ideas.md` is a checklist of what the owner wants, written with Alt+N, the lightbulb at the top or on the phone. Each idea ends with its project ("in slop-factory"). For this app read those of `slop-factory`, and those without a project or with the name of a page, such as "in settings". The others are for other projects. Change `- [ ]` to `- [x]` for each idea you finish, and leave every other line as it is. This is the one file agents may change in the data folder.
  - `activity/YYYY-MM.ndjson` shows what the owner uses: time per project, thread and panel, shortcuts, commands, files and sites. Only read it. Keep message text, typed text, full web addresses and secrets out of it.
  - Never commit either one, quote them in a commit or send them anywhere: this repo is public.

## Long-term goal: all Rust

The owner wants this app to become all Rust in the end, server and screens, and to stay small and made for them. They do not want to follow T3 Code closely, because they dislike its interface and clutter.

- **The Rust app is the version the owner chose** (25 December 2026): `rust-ui/` is the window, `rust/` the server, and together they make one `slop-factory.exe`. Its releases are on GitHub under `rust-v*`. New features for it go there. It is the only version the owner uses.
- **Every app feature must be usable through `slop`.** Add or update a discoverable CLI command in the same change as any new app feature. Reuse the desktop action or server handler, preserve its permission checks and document how an agent can invoke it and verify the result.
- **Build it on GitHub only.** The laptop has no Rust. Each push of Rust code to `main` or to a branch `cloud/...` starts the workflow "Build". It keeps the program with its `VERSION.txt` for 30 days: `gh run download <run> --repo salxz696969/slop-factory`. Do not start Claude cloud sessions for builds. Check the SHA-256, then try it on a copy made with `trial/prepare-trial.mjs`, never on `~/.t3`.
- **The other versions stay on their branches** and out of `main`: `cloud/electron-app` and `cloud/tauri-app`.
- **Every push of code to `main` is released by itself** when the workflow passes (the owner asked for it on 26 December 2026), and their app offers it within minutes. So push unfinished work to a branch `cloud/...`, never to `main`. Take a bad release back by reverting its commits on `main`. Do not make releases by hand.
- **Give `gh` always `--repo salxz696969/slop-factory`.** Without it, `gh` uses the repo of T3 Code here.
- **Update only for a reason.** Take something from T3 Code when it keeps the app working (new Claude or Codex versions, Windows), fixes lost data or a security hole, makes something the owner uses clearly faster, or is a feature the owner would use. Leave the rest, above all new interface, settings, providers and mobile clients.
- **Review each stable release, not the nightly ones.** A weekly cloud task does this and writes `UPSTREAM-REVIEW.md` on the branch `cloud/upstream-review`: what is worth rewriting in Rust, what is not, and why. It changes no code.
- **The owner decides.** Tell them when that file has a review they have not answered. A click on "Rewrite in Rust" on the page "T3 Code updates" of the app is their yes to rewrite that item. Rewrite only what they agree to, in the style of the Rust code, and do not merge upstream for it.

## Updating from upstream

This repo starts from a snapshot, so it shares no Git history with upstream. The last upstream commit merged in is recorded here:

`UPSTREAM_BASE=6eb265d416aad12790a8886fd9fcfa55c7eee30e`

To update, fetch the new commit with `git fetch --depth 1 upstream <commit or tag>`, fetch the base commit the same way if it is missing, then run `git merge-tree --write-tree --merge-base=<UPSTREAM_BASE> HEAD FETCH_HEAD`. Resolve conflicts, commit the result and change `UPSTREAM_BASE`.

---

# T3 Code

> This is the guide of the original project. Everything it describes is deleted here: `apps`, `packages`, their dev servers, checks, scripts and several of the docs it links to. Read it only to understand T3 Code itself. For this app, read [rust-ui/NOTES.md](rust-ui/NOTES.md) and [rust/NOTES.md](rust/NOTES.md).

T3 Code is a minimal GUI for coding agents. A Node WebSocket server wraps provider CLIs and agents (Codex, Claude Code, Cursor, Grok, OpenCode, Antigravity, Kiro, Pi, Muse Code, fx) and serves web, desktop, and mobile clients.

You can think of T3 Code as an open source "bring-your-own-subscription" alternative to apps like Claude Desktop, Codex App, Cursor Glass and Conductor.

## What makes T3 Code special?

We have over 500,000 users who love T3 Code. It's important we maintain the things they love as we continue to iterate on the product. Here's a brief list of the things we can never compromise on.

### 1. Open at the core

T3 Code is truly open. We share our roadmap, we share how we think about things, and of course we share all our code. A large number of our users run forks (our MIT license covers source code only, not T3 Code's trademarks or branding; see [TRADEMARK.md](TRADEMARK.md)). We work in the open, and should strive to stay that way.

### 2. Performance without compromise

Lots of apps have gotten bogged down with bad tech decisions and "slop". We have not, and we're proud of the performance of T3 Code. We regularly audit for performance regressions, often caused by sending too much data over websockets, css animations causing gpu spikes, lists being hard to render, and more. Make sure all changes are considerate of performance impact.

### 3. Remote ready

The architecture of T3 Code's websocket layer (`t3`) enables a lot of awesome remote features. These have become core to the product. Whether users are connecting directly over their local network, using Tailscale, or leaning in fully with T3 Connect (our tunnel solution, also in this repo), we need to make sure new features are properly supported.

### 4. Multi-surface

T3 Code has 3 key app surfaces: **web**, **desktop**, and **mobile**.

**Web** is kind of two surfaces, as we have the public facing "app.t3.codes" as well as locally hosting the web app through the `t3` command. Both need to be supported by all new features where reasonable.

**Desktop** is the main surface most users install first. It's a full Electron app that bundles the server runner as well. The desktop app can also be used as the host server, allowing remote connections from app.t3.codes or the mobile app.

**Mobile** is a React Native app for both iOS and Android, available on the App Store and Google Play. The mobile app allows for connecting to any T3 Code server to control work remotely.

## A note from Theo

I like ambitious ideas, simple systems, and software that feels obvious. Do not preserve complexity just because it already exists. Do not introduce machinery because it looks architecturally impressive. Understand the real constraint, then fight for the smallest model that makes the correct behavior unsurprising.

Channel both "measure twice, cut once" and "yagni". Fight scope creep. Try to honor the dev's intent in both a minimal and realistic fashion.

The rest of this document is meant to help you navigate the codebase and make changes effectively. Think of these instructions less as "hard rules", more as "good defaults". The developer's preferences should be able to override anything here.

Of note: Most T3 Code contributions will come from T3 Code itself, often controlled remotely. This means you should be careful about accessing data, killing dev servers, and other things that may damage the T3 Code instance that the contributor is using.

## Terminology

- **you** = the agent reading this file. **we / us / maintainers** = Theo, Julius, and the people building T3 Code. **user** = person driving coding agents in T3 Code. **agent** = coding agent running inside T3 Code.
- Domain terms (environment, project, thread, turn, provider, checkpoint, etc.): [00_glossary.md](docs/internals/00_glossary.md).

## The three ways to hurt yourself

1. **Killing by pattern.** Never `pkill -f`, `pgrep | kill`, or `kill` a PID you found by matching a name, path, or worktree string. Your own agent process has this worktree's path in its argv, and this machine runs several other dev servers at once. Kill only a PID you captured at spawn, or the owner of your port from `ss -H -ltnp` after confirming `/proc/<pid>/cwd` is your worktree.
2. **Writing to the live install.** `~/.t3/userdata` is the developer's real T3 Code database, in use while you work. Reading or copying from it is fine. Never start a server against it, never open it read-write, never clean it up.
3. **Baking in origins.** Never set `VITE_HTTP_URL` or `VITE_WS_URL` for dev. Dev is single-origin and Vite proxies `/api`, `/ws`, `/oauth`, and `/.well-known`. Setting them bakes localhost into the bundle and silently breaks every remote browser.

## Hit every surface

The most common defect in this repo is a change that works on the path you tested and is missing everywhere else. Before calling any feature or fix done, walk this list and fill in the PR's **Surfaces** section (the `Surface Parity` review check reads it):

- **Entry points.** Chat view, Settings, command palette, and keybindings. Fixing one is not fixing the feature.
- **Clients.** Web, desktop (Electron shell/IPC), `apps/mobile` (React Native, shipping today) and `apps/mobile-nitro` (Nitro UI, the future mobile client). Every feature or user-visible change ships on all of them in the same PR; a follow-up, "deferred" or "separate PR" is never a reason to skip one, only the reasons in [18_client-parity.md](docs/internals/18_client-parity.md) are (platform-bound work, or a client that lacks the changed feature, never for a new feature). Core-command keyboard shortcuts belong on both mobile clients (iPad hardware keyboards).
- **Shared logic.** Non-rendering logic goes in `packages/client-runtime`, never a new copy in an app, even if only one client uses it today. Before fixing such logic in one app, search the other apps and `client-runtime` for a copy and fix every copy, or replace them with the shared version.
- **Providers.** Every provider adapter needs a decision, even if the decision is "not supported here".
- **Agents.** Capabilities a user triggers are service methods reachable by MCP tools and scheduled tasks, not inline handler code. A new field on a user command reaches the matching MCP tool's input too.
- **Contracts.** Wire changes go in `packages/contracts` so server, web, mobile, and desktop follow.
- **Reverse states.** Every way in needs a way out and a way to see it (snooze/unsnooze, close/reopen). A one-way door is a bug.
- **Connection modes.** Local, remote/relay, and tunnel; multi-device and multi-environment.
- **Languages.** Translate user-facing copy in `apps/{web,mobile}/src/i18n/translations` (`vp run i18n:generate` / `vp run i18n:check`) and `apps/marketing/src/i18n`. See [14_i18n.md](docs/internals/14_i18n.md).
- **Docs.** Check whether the change makes existing guidance inaccurate. Follow [Documentation](#documentation).

## Dev servers and test data

See [00_development.md](docs/operations/00_development.md) for setup, ports, seeding (`vp run migrate-dev-db`), and [reusable dev auth](docs/operations/00_development.md#reusable-dev-credential). Agent-specific rules:

- **Worktree setup:** Wait while `.t3/setup-running` names a live PID; do not run `vp i` concurrently. If no `.t3/setup-*` marker exists, run `vp i` yourself.
- **Process lifecycle:** Start dev servers, Metro, and builds from your own shell so they exit with your session—never detach with `systemd-run`, `nohup`, `setsid`, or `tmux` unless asked. Stop background tasks with your harness's own stop (`vp` does not forward SIGTERM to child Vite/server processes).
- **Sharing (`vp run dev --share`):** Wait for `pairingUrl:` and hand the full URL to the user. Never wire `tailscale serve` by hand, open the URL yourself, or consume the user's one-time pairing link. Mint another with `node apps/server/src/bin.ts pair` if needed.
- **Test data:** Always copy in (never symlink) and refresh `statev2.sqlite`, not `state.sqlite`. Bring `secrets` / `settings.json` only if the flow under test needs them.
- **Extra checkouts:** Put `git worktree add` next to this worktree, not in `/tmp`, and remove it when done.

## Verifying

- Before you push, run `vp run check:changed`. **Do not run repo-wide checks** (`vp run -r test`) unless asked—CI owns the full suite.
- Iterate with `vp test run <files>` (add `-t "<name>"` for large files) and `vp run check <paths>` (format, lint, type errors and the Effect rules in one pass; without paths it checks the whole workspace in about a minute). Plain `vp lint` and `vp check` fail with an unknown `effecttsgo` plugin: only this script loads the Effect build of Oxlint. Run `node -e` snippets from the owning package (`effect` does not resolve from repo root).
- Proof of a fix is not automatically a permanent test: commit a new test only when it clears the keep bar in [15_testing.md](docs/internals/15_testing.md) (zero new tests is valid, and almost never add a new standalone test file for a single bug fix). Follow [15_testing.md](docs/internals/15_testing.md) for draining async work (no sleeps/polling), web browser tests (`await using screen = await render(...)`), and real-app [Scenarios](docs/internals/15_testing.md#scenarios) (`vp run scenarios:prove`).
- Give user-visible frontend changes one integrated pass in a real client: `test-t3-app` for web, `test-t3-mobile` for mobile (primary agent only; subagents do not launch dev servers). Inspect the rendered result and walk the flow as a user using the feature—checking layout, visual hierarchy, and ergonomics—and fix anything rough until you are satisfied before handing back. Use the free `Replay (dev)` provider unless the change depends on a real provider (then pick its cheapest model, e.g. Haiku or Luna). On mobile, run `vp run mobile:install <ios|android> [device-id]` before Metro rather than rebuilding from scratch.

## Pull requests

- Never make a PR unless the developer explicitly asks you to do so.
- `origin` is not always GitHub. Check `git remote get-url origin` before your first forge command and use that forge's CLI and skill. See [Forge mirror](docs/operations/00_development.md#forge-mirror-optional).
- Conventional commit titles, plain language: `fix(web): new threads no longer spike CPU`.
- Body: the problem in a sentence or two, then how you fixed it. In Verification, list your proof (including ephemeral repro output or captures); `Tests kept: none` is normal when a fix does not clear the keep bar. End with the model and harness that did the work.
- UI changes need before/after images; motion or timing needs a short video. Upload PR evidence to GitHub—never commit PR-only screenshots or assets.
- One request is one PR. Split only when asked. Outside contributions follow [CONTRIBUTING.md](CONTRIBUTING.md#one-problem).
- When babysitting: call `watch_pull_request` and end your turn. Do not poll or sleep. Verify each bot finding against the source, fix real ones, dismiss false positives with a written reason. Stay quiet when nothing is new; stop when bots are green on the latest commit.

## Documentation

Most code changes do not need an internal documentation change. Agents can read the code.

- `docs/internals/` is for architectural decisions and their reasons, constraints that span components, and implementation traps that are hard to discover from the source. Before adding a paragraph, ask what a maintainer would get wrong without it. If reading the relevant code answers the question, leave it out.
- Do not document every feature, enumerate fields, methods, constants, timeouts, or migration numbers, narrate control flow, maintain file catalogs, or append PR summaries. Anything that can drift will drift; types, tests, and code already record the implementation. The glossary defines shared vocabulary; it is not a feature index.
- A local reason the code can't show goes in a short nearby code comment. Use an internal doc when the reasoning crosses boundaries or needs context the code cannot carry well. Link to the relevant source instead of copying it.
- When a documented decision or constraint changes, rewrite or remove the affected text. Do not append another account of the new behavior. A new internal page needs a distinct, durable reason to exist.
- `docs/user/` helps users accomplish tasks in the shipped product's voice, without implementation details or contributor tooling. Focus on what a feature does, how to start, and anything unintuitive—not descriptions of buttons, layouts, or UI tweaks.
- `docs/operations/` holds maintainer setup, release, and debugging runbooks. Keep end-user server instructions in `docs/user/`.

## Plans and work artifacts

- Do not commit implementation plans, research notes, or agent scratch files (keep temporary material outside the worktree).
- Track active maintainer work in its GitHub issue or project item; external proposals belong in Ideas discussions. A merged PR is the implementation record.

## Where code lives

- `apps/server` - WebSocket, event-sourced orchestration (`Orchestrator` → `EventSink` → `EffectWorker`), providers, checkpointing. Read [02_effect-services.md](docs/internals/02_effect-services.md).
- `apps/web` - React/Vite UI. `apps/mobile` is React Native; `apps/mobile-nitro` is the Nitro UI mobile client that will supersede it; `apps/marketing` is the site.
- `packages/contracts` - Effect/Schema wire contracts plus small derived helpers. No heavy runtime logic.
- `packages/shared` - shared runtime utils, subpath exports, no barrel.
- `packages/client-runtime` - client connection and domain state shared by web and mobile.

### Internal docs by area

Read the matching doc before changing code in that area; code review enforces them.

| Area                                       | Read first                                                                                                                                                                                        |
| ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Architecture & orchestration               | [00_glossary.md](docs/internals/00_glossary.md), [01_architecture.md](docs/internals/01_architecture.md)                                                                                          |
| Server Effect services & errors            | [02_effect-services.md](docs/internals/02_effect-services.md)                                                                                                                                     |
| Providers & ACP                            | [03_providers.md](docs/internals/03_providers.md)                                                                                                                                                 |
| Auth, MCP, guest links, assets, security   | [04_environment-auth.md](docs/internals/04_environment-auth.md), [SECURITY.md](SECURITY.md)                                                                                                       |
| Remote routes, peer links, previews        | [05_remote.md](docs/internals/05_remote.md)                                                                                                                                                       |
| T3 Connect & relay                         | [06_t3-connect.md](docs/internals/06_t3-connect.md)                                                                                                                                               |
| Server updates & crash recovery            | [07_server-updates.md](docs/internals/07_server-updates.md)                                                                                                                                       |
| Telemetry & analytics                      | [08_product-analytics.md](docs/internals/08_product-analytics.md)                                                                                                                                 |
| Client connection & sync runtime           | [09_connection-runtime.md](docs/internals/09_connection-runtime.md)                                                                                                                               |
| Web UI primitives, styles & React Compiler | [10_web-ui.md](docs/internals/10_web-ui.md)                                                                                                                                                       |
| Mobile layout, navigation & dev lifecycle  | [11_mobile-layout.md](docs/internals/11_mobile-layout.md), [12_mobile-navigation.md](docs/internals/12_mobile-navigation.md), [13_mobile-development.md](docs/internals/13_mobile-development.md) |
| Translations & UI copy                     | [14_i18n.md](docs/internals/14_i18n.md)                                                                                                                                                           |
| Writing & reviewing tests                  | [15_testing.md](docs/internals/15_testing.md)                                                                                                                                                     |
| Wire budgets, server metrics & perf        | [16_performance-regressions.md](docs/internals/16_performance-regressions.md)                                                                                                                     |
| Repo & package scripts                     | [17_scripts.md](docs/internals/17_scripts.md)                                                                                                                                                     |
| Client parity across web and mobile        | [18_client-parity.md](docs/internals/18_client-parity.md)                                                                                                                                         |

## Taste

- Complexity belongs at the adapter boundary. Orchestration stays pure, UI stays dumb.
- Client mutations use `createEnvironmentRpcCommand`, declare protected methods in `CLIENT_GUARDED_RPC_SCOPES`, and gate UI with `permissionAtom` (server stays authoritative). Keep raw RPC clients inside `rpc/`.
- Server features are Effect services using `Effect.fn("Service.operation")` with thin transport handlers; see [02_effect-services.md](docs/internals/02_effect-services.md).
- `apps/web/src/components/ui` exports own their look (`shadcn/no-restyle` enforces this); see [10_web-ui.md](docs/internals/10_web-ui.md).
- Inferred types over annotations. `any` is the enemy.
- Default to no comment. Write one only for a constraint, external quirk, or invariant the code can't show (1–4 lines max; `t3code/no-low-value-comments` enforces this).
- React effects are only for synchronizing with external systems. Derive in render and act in handlers; any remaining effect states its reason via `// oxlint-disable-next-line t3code/no-unreasoned-state-sync -- <why>`.
- No continuously repainting animations; they peg the GPU on high-refresh displays.
- Security matters, but do not over-index on dev-mode or maintainer-only features. Read [SECURITY.md](SECURITY.md) before auditing or triaging reports.
- If a rule here fights the task in front of you, say so loudly and get a human sign-off before breaking it.
