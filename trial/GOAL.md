# Goal: a Rust app to compare with the TypeScript one

**The owner's words:** "It should be a rewrite to those languages, so it should behave the same, look the same, everything the same, just different language. I just want to see the resources use difference."

So each version is a rewrite of the server (`apps/server`) in another language, and the main result is a fair comparison of **memory, CPU, start-up time and disk use** between TypeScript and Rust. A difference in behaviour is a bug, not a choice: same screens, same words, same order, same defaults, same errors, same stored data. The owner dropped the Rattle version on the evening of 2026-12-24, so skip anything below that mentions it. This file is the goal for the Rust version. It lives only on trial branches and never goes to `main`.

The screens run in the browser and stay the **existing web app** (`apps/web`, unchanged), so they look the same by definition. What is rewritten is everything behind them. The TypeScript server stays exactly as it is. Change nothing outside your own folder (`rust/` or `rattle/`), this folder and nothing in `packages/contracts`. Speak the protocol that the web app already speaks.

## The list

In order of use. An item is done when a person cannot tell in the real web app which server is running. Compare with the TypeScript server side by side: the same steps on the same data, then the screenshots, the WebSocket frames and the database rows. Numbers count only for items that both servers do in full. Do them in this order unless your job says otherwise. One item that truly works beats three that nearly do.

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

After the list, go on with the rest of what `apps/server` does, in the order the owner would miss it: checkpoints that roll files back, pull requests, the MCP tools agents use, speech, scheduled tasks and workflows, other providers, the phone app and remote access. The whole server is about 399,000 lines, so nobody expects all of it in one run. Until something is there, the web app must say so plainly. Keep a list in the README of **everything** that is still missing, because missing parts make a server look lighter than it is.

## Rules for both

- **Data.** Same SQLite tables, same meaning, so that the web app and the other servers can read what you write. Work only on a folder made for the trial. Offer an `import` command that makes a consistent copy of an existing data folder and never writes to the original. Refuse to open for writing a folder that another server has open, and any folder named `.t3` or below one. Commit an event, its projections and its receipt in one transaction, as `docs/internals/01_architecture.md` explains.
- **Security is not optional.** Listen on 127.0.0.1 only. Check the session, its scopes and the origin on every request and socket, as the original does. Never log secrets, messages or typed text. This server can run commands on the owner's laptop.
- **Real agents cannot be tried in the cloud,** because nobody is signed in there. Read how `ClaudeAdapter.ts` and `CodexAdapter.ts` start the programs (`claude` with streaming JSON, `codex app-server`) and write small stand-ins for both that speak the same protocol, in your own folder. The laptop session tries the real ones. Do not sign in anywhere and do not use the credentials of the sandbox.
- **No fake results.** Something that is not done must say so in the app. Never return made-up data to make a check pass.
- The repo is public: no secrets, personal details, databases, logs or screenshots. Short plain commit messages with no agent names, attribution or co-author lines. Do not push to `main`, do not open a pull request, leave GitHub Actions off, never force-push.

## What to leave behind

`README.md` in your folder, in plain language for someone who is not a programmer: how to start it, the 15 items above with **works / partly / missing** and how each was tested, what is not as safe as the original, and the numbers. `trial/bench.mjs` measures any of the three servers the same way: start to first list, listing threads, opening a long thread, sending a message to a stand-in agent until its last word shows, memory while idle and with one running reply, and CPU while a reply streams. The Rust core job writes it; the others use it. Five runs each, middle result.

Measure resources fairly, because they are the point of the trial:

- Release builds of all three, the same data, the same steps, the same stand-in agents, the same machine.
- Count the server with all its helper processes, but report the agents (`claude`, `codex`), the terminal shells and the browser apart: they are the same in every version.
- Memory (private and total) and CPU while idle for 5 minutes, with 1, 3 and 10 replies streaming, with a terminal printing a lot, and after an hour of use to show leaks. Start-up time, size on disk, and bytes written per message.
- Next to each number, say which parts of the TypeScript server were running that the other one does not have. Also measure the TypeScript server with those parts turned off where a setting allows it.
