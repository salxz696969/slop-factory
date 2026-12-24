// Sends the same `!` commands to both servers. See ask.mjs for what must run.
import * as NodeTimersPromises from "node:timers/promises";
import * as NodeFS from "node:fs";
import { differences, issueToken, ports } from "./ask.mjs";

const folder = process.argv[2];
const token = issueToken(folder);
const reader = issueToken(
  folder,
  "--scope",
  "orchestration:read",
  "--scope",
  "orchestration:operate",
);
const at = ports(folder);
const send = async (port, body, headers = {}, signal) => {
  const response = await fetch(`http://127.0.0.1:${port}/api/shell-command`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${token}`, ...headers },
    body: typeof body === "string" ? body : JSON.stringify(body),
    signal,
  });
  const text = await response.text();
  return { status: response.status, body: text && { ...JSON.parse(text), traceId: "" } };
};
let failed = 0;
async function compare(name, ...request) {
  const [left, right] = await Promise.all([at.typescript, at.rust].map((p) => send(p, ...request)));
  const found = differences(left, right);
  failed += found.length > 0;
  console.log(found.length === 0 ? "same     " : "DIFFERENT", name, left.status);
  for (const line of found) console.log("   ", line);
}
const run = (command, cwd = "/tmp") => ({ cwd, command });
await Promise.all([
  compare("output and exit code", run("echo one; echo two >&2; exit 4")),
  compare("no output", run("true")),
  compare("colours", run("printf '\\033[1;31mred\\033[0m \\033]0;title\\007x\\r\\ny  \\n\\n'")),
  compare("a long output", run("seq 1 20000")),
  compare("letters outside the basic plane", run("for i in $(seq 9000); do printf '😀é\\n'; done")),
  compare("more than 4 MiB", run("yes abcdefg | head -c 9000000")),
  compare("reads nothing", run("cat")),
  compare("hidden variables", run("env | grep -E '^(T3CODE|VITE|PORT|NO_COLOR)' | sort")),
  compare("a missing folder", run("pwd", "/does/not/exist")),
  compare("ended by a signal", run("kill -9 $$")),
  compare("not JSON", "{"),
  compare("a missing field", { cwd: "/tmp" }),
  compare("a wrong type", { cwd: "/tmp", command: 5 }),
  compare("no session", run("id"), { authorization: "Bearer nonsense" }),
  compare("a session without the terminal", run("id"), { authorization: `Bearer ${reader}` }),
  compare("another site", run("id"), {
    authorization: "",
    cookie: `t3_session_13773=${token}`,
    origin: "http://evil.example",
  }),
]);
for (const [name, port] of Object.entries(at)) {
  const mark = `/tmp/slop-dropped-${name}`;
  NodeFS.rmSync(mark, { force: true });
  const stop = new AbortController();
  const request = send(port, run(`(sleep 2; touch ${mark}) & wait`), {}, stop.signal);
  setTimeout(() => stop.abort(), 500);
  await request.catch(() => {});
  await NodeTimersPromises.setTimeout(2500);
  console.log(
    name,
    NodeFS.existsSync(mark) ? "KEPT RUNNING after" : "stopped with",
    "a dropped request",
  );
  failed += NodeFS.existsSync(mark);
}
process.exit(failed ? 1 : 0);
