#!/usr/bin/env node
// The stand-in of `claude`, with a memory: like the real program it keeps each conversation in a
// file, and refuses to go on with one that has no file.
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";

const args = process.argv.slice(2);
const option = (name) =>
  args.find((arg) => arg.startsWith(`${name}=`))?.slice(name.length + 1) ??
  (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const home = process.env.CLAUDE_CONFIG_DIR || NodePath.join(NodeOS.homedir(), ".claude");
const folder = NodePath.join(home, "projects", process.cwd().replaceAll(/[^A-Za-z0-9]/g, "-"));
const file = (session) => NodePath.join(folder, `${session}.jsonl`);
const resume = option("--resume");
if (resume && !NodeFS.existsSync(file(resume))) {
  const reason = `No conversation found with session ID: ${resume}`;
  console.log(
    JSON.stringify({
      type: "result",
      subtype: "error_during_execution",
      is_error: true,
      duration_ms: 0,
      num_turns: 0,
      session_id: resume,
      errors: [reason],
    }),
  );
  console.error(reason);
  process.exit(1);
}
const session = resume ?? option("--session-id");
if (session) {
  NodeFS.mkdirSync(folder, { recursive: true });
  const message = { role: "user", content: "made up" };
  const line = { type: "user", uuid: session, sessionId: session, cwd: process.cwd(), message };
  NodeFS.appendFileSync(file(session), `${JSON.stringify(line)}\n`);
}
await import("../../rust/standins/claude.mjs");
