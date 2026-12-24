# Goal: a Rust app and a Rattle app to compare with the TypeScript one

The owner uses Slop Factory with its TypeScript server (`apps/server`). They want to know which of three versions is the best **as an app they can really use**: TypeScript, Rust or Rattle. This file is the goal for the other two. It lives only on trial branches and never goes to `main`.

A version is the **existing web app** (`apps/web`, unchanged) on a different server. The TypeScript server stays exactly as it is. Change nothing outside your own folder (`rust/` or `rattle/`), this folder and nothing in `packages/contracts`. Speak the protocol that the web app already speaks.

## The list

In order of use. A version is judged by how many of these a person can do in the real web app, in a browser, and then by speed and memory. Do them in this order unless your job says otherwise. One item that truly works beats three that nearly do.

1. **Start and sign in.** One command starts it and prints a pairing link, as the TypeScript server does. The session survives a restart.
2. **Projects and threads.** See them in their groups, live. Add and remove a project. Open the scratch project ("My laptop").
3. **Open a long thread**, and load its older messages.
4. **Talk to Claude.** Start a thread, send a message, see the reply and its tool calls stream in, send another message in the same conversation.
5. **Talk to Codex**, the same way.
6. **Stop, queue and steer.** Stop a running reply. Send a message while one is running.
7. **Approvals and questions.** Answer the ones an agent asks for, and use the access modes.
8. **Thread actions.** Rename, mark as done, archive, bring back, delete.
9. **Images and files** attached to a message, and images shown in the chat.
10. **Terminal** at the bottom: type, resize, close, several of them.
11. **Files and changes.** The file viewer with code, Markdown, images and PDF; the diff viewer with uncommitted changes, commits and the changes of one turn.
12. **Settings.** Provider accounts, model and effort choice, and shortcuts are read, changed and kept.
13. **Restart.** Stop the server in the middle of a reply and start it again: nothing is lost, nothing stays "working" for ever, and the thread can go on.
14. **Activity log and idea box** (`apps/server/src/activity`).
15. **In-app browser** (`apps/server/src/preview`): only when everything above works.

Not needed: the phone app, T3 Connect, remote access, pull requests, speech, workflows, scheduled tasks, MCP tools, other providers, checkpoints that roll files back, telemetry. Leave them out, and answer their requests with an empty or clear result so that the web app shows no error.

## Rules for both

- **Data.** Same SQLite tables, same meaning, so that the web app and the other servers can read what you write. Work only on a folder made for the trial. Offer an `import` command that makes a consistent copy of an existing data folder and never writes to the original. Refuse to open for writing a folder that another server has open, and any folder named `.t3` or below one. Commit an event, its projections and its receipt in one transaction, as `docs/internals/01_architecture.md` explains.
- **Security is not optional.** Listen on 127.0.0.1 only. Check the session, its scopes and the origin on every request and socket, as the original does. Never log secrets, messages or typed text. This server can run commands on the owner's laptop.
- **Real agents cannot be tried in the cloud,** because nobody is signed in there. Read how `ClaudeAdapter.ts` and `CodexAdapter.ts` start the programs (`claude` with streaming JSON, `codex app-server`) and write small stand-ins for both that speak the same protocol, in your own folder. The laptop session tries the real ones. Do not sign in anywhere and do not use the credentials of the sandbox.
- **No fake results.** Something that is not done must say so in the app. Never return made-up data to make a check pass.
- The repo is public: no secrets, personal details, databases, logs or screenshots. Short plain commit messages with no agent names, attribution or co-author lines. Do not push to `main`, do not open a pull request, leave GitHub Actions off, never force-push.

## What to leave behind

`README.md` in your folder, in plain language for someone who is not a programmer: how to start it, the 15 items above with **works / partly / missing** and how each was tested, what is not as safe as the original, and the numbers. `trial/bench.mjs` measures any of the three servers the same way: start to first list, listing threads, opening a long thread, sending a message to a stand-in agent until its last word shows, memory while idle and with one running reply, and CPU while a reply streams. The Rust core job writes it; the others use it. Five runs each, middle result.
